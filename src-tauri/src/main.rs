#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

const VIDEO_EXTENSIONS: &[&str] = &["mkv", "mp4", "mov", "webm", "avi", "flv", "m4v"];
const MAX_WORKERS: usize = 4;

struct Job {
    output: String,
    child: Child,
}

#[derive(Default)]
struct ConversionControl {
    stop_requested: AtomicBool,
    running: AtomicBool,
    jobs: Mutex<Vec<Job>>,
}

#[derive(Serialize)]
struct FfmpegCheckResult {
    available: bool,
    path: Option<String>,
}

#[derive(Serialize, Clone)]
struct VideoItem {
    file_name: String,
    path: String,
    output_path: String,
    converted: bool,
}

#[derive(Serialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ConversionEvent {
    Started { total: usize },
    FileStart { file_name: String },
    FileProgress {
        file_name: String,
        ratio: f64,
        speed: f64,
        encoded_secs: f64,
    },
    FileDone { file_name: String, processed: usize },
    FileError {
        file_name: String,
        reason: String,
        processed: usize,
    },
    Finished { stopped: bool },
}

fn is_supported_video(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    path.extension()
        .and_then(|s| s.to_str())
        .map(|ext| VIDEO_EXTENSIONS.iter().any(|allowed| allowed.eq_ignore_ascii_case(ext)))
        .unwrap_or(false)
}

fn output_mp3_path(folder: &Path, video_path: &Path) -> Option<PathBuf> {
    let stem = video_path.file_stem()?.to_str()?;
    Some(folder.join("audio").join(format!("{stem}.mp3")))
}

fn is_already_converted(mp3_path: &Path) -> bool {
    fs::metadata(mp3_path)
        .map(|meta| meta.is_file() && meta.len() > 0)
        .unwrap_or(false)
}

fn find_ffmpeg() -> Option<String> {
    let binary_name = if cfg!(target_os = "windows") {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            for candidate in [
                exe_dir.join(binary_name),
                exe_dir.join("../Resources").join(binary_name),
                exe_dir.join("../Resources/binaries").join(binary_name),
            ] {
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let dev_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries/ffmpeg-aarch64-apple-darwin");
        if dev_bin.is_file() {
            return Some(dev_bin.to_string_lossy().into_owned());
        }
    }

    #[cfg(target_os = "windows")]
    {
        let dev_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries/ffmpeg-x86_64-pc-windows-msvc.exe");
        if dev_bin.is_file() {
            return Some(dev_bin.to_string_lossy().into_owned());
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(binary_name);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }

    #[cfg(target_os = "macos")]
    for fallback in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
        let candidate = Path::new(fallback);
        if candidate.is_file() {
            return Some(fallback.to_string());
        }
    }

    None
}

fn scan_directory_videos(folder: &Path) -> Result<Vec<VideoItem>, String> {
    if !folder.is_dir() {
        return Err("所选路径不是有效文件夹".to_string());
    }

    let entries = fs::read_dir(folder).map_err(|e| format!("读取文件夹失败: {e}"))?;
    let mut videos = Vec::new();

    for entry_res in entries {
        let entry = match entry_res {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if !is_supported_video(&path) {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let out_path = match output_mp3_path(folder, &path) {
            Some(p) => p,
            None => continue,
        };
        let converted = is_already_converted(&out_path);
        videos.push(VideoItem {
            file_name,
            path: path.to_string_lossy().into_owned(),
            output_path: out_path.to_string_lossy().into_owned(),
            converted,
        });
    }

    videos.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    Ok(videos)
}

fn cleanup_partial_file(path: &Path) {
    if path.exists() {
        let _ = fs::remove_file(path);
    }
}

fn lock_jobs(jobs: &Mutex<Vec<Job>>) -> std::sync::MutexGuard<'_, Vec<Job>> {
    jobs.lock().unwrap_or_else(|e| e.into_inner())
}

fn take_job(ctrl: &ConversionControl, output: &str) -> Option<Job> {
    let mut jobs = lock_jobs(&ctrl.jobs);
    let idx = jobs.iter().position(|j| j.output == output)?;
    Some(jobs.remove(idx))
}

fn parse_clock(clock: &str) -> Option<f64> {
    let mut parts = clock.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(h * 3600.0 + m * 60.0 + s)
}

fn extract_duration(line: &str) -> Option<f64> {
    let rest = line.split("Duration:").nth(1)?.trim();
    let clock = rest.split(',').next()?.trim();
    parse_clock(clock)
}

fn extract_time_and_speed(line: &str) -> Option<(f64, f64)> {
    let rest = line.split("time=").nth(1)?.trim();
    let clock = rest.split_whitespace().next()?;
    let encoded = parse_clock(clock)?;
    let speed = line
        .split("speed=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|tok| tok.trim_end_matches('x').parse::<f64>().ok())
        .unwrap_or(0.0);
    Some((encoded, speed))
}

fn clip_reason(line: &str) -> String {
    let trimmed = line.trim();
    if trimmed.chars().count() <= 180 {
        trimmed.to_string()
    } else {
        trimmed.chars().take(180).collect()
    }
}

fn read_ffmpeg_progress(
    app: AppHandle,
    file_name: String,
    mut stderr: impl Read,
    last_err: Arc<Mutex<String>>,
) {
    let mut duration: Option<f64> = None;
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 512];

    loop {
        let n = match stderr.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(i) = buf.iter().position(|b| *b == b'\n' || *b == b'\r') {
            let line_bytes: Vec<u8> = buf.drain(..=i).collect();
            let line = String::from_utf8_lossy(&line_bytes).trim().to_string();
            if line.is_empty() {
                continue;
            }
            if duration.is_none() {
                if let Some(d) = extract_duration(&line) {
                    if d > 0.0 {
                        duration = Some(d);
                    }
                }
            }
            if let Some((encoded, speed)) = extract_time_and_speed(&line) {
                if last_emit.elapsed() < Duration::from_millis(250) {
                    continue;
                }
                last_emit = Instant::now();
                let ratio = duration
                    .filter(|d| *d > 0.0)
                    .map(|d| (encoded / d).clamp(0.0, 0.999))
                    .unwrap_or(0.0);
                let _ = app.emit(
                    "conversion-event",
                    ConversionEvent::FileProgress {
                        file_name: file_name.clone(),
                        ratio,
                        speed,
                        encoded_secs: encoded,
                    },
                );
            } else if line.contains("Error")
                || line.contains("Invalid")
                || line.contains("failed")
                || line.contains("matches no streams")
            {
                if let Ok(mut guard) = last_err.lock() {
                    *guard = clip_reason(&line);
                }
            }
        }
    }
}

enum Wait {
    Done(ExitStatus),
    Stopped,
}

fn conversion_worker(
    app: AppHandle,
    ffmpeg_bin: String,
    ctrl: Arc<ConversionControl>,
    queue: Arc<Mutex<Vec<VideoItem>>>,
    processed: Arc<AtomicUsize>,
    stopped_any: Arc<AtomicBool>,
) {
    loop {
        if ctrl.stop_requested.load(Ordering::SeqCst) {
            stopped_any.store(true, Ordering::SeqCst);
            break;
        }

        let item = {
            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
            if q.is_empty() {
                None
            } else {
                Some(q.remove(0))
            }
        };
        let Some(item) = item else { break };

        let out_path = PathBuf::from(&item.output_path);
        if is_already_converted(&out_path) {
            let n = processed.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = app.emit(
                "conversion-event",
                ConversionEvent::FileDone {
                    file_name: item.file_name,
                    processed: n,
                },
            );
            continue;
        }

        let _ = app.emit(
            "conversion-event",
            ConversionEvent::FileStart {
                file_name: item.file_name.clone(),
            },
        );

        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;

            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.args([
            "-hide_banner",
            "-nostdin",
            "-y",
            "-vn",
            "-sn",
            "-dn",
            "-i",
            &item.path,
            "-map",
            "0:a:0",
            "-c:a",
            "libmp3lame",
            "-q:a",
            "2",
            &item.output_path,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                cleanup_partial_file(&out_path);
                let n = processed.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = app.emit(
                    "conversion-event",
                    ConversionEvent::FileError {
                        file_name: item.file_name,
                        reason: format!("启动 ffmpeg 失败: {e}"),
                        processed: n,
                    },
                );
                continue;
            }
        };

        let stderr = child.stderr.take();
        {
            let mut jobs = lock_jobs(&ctrl.jobs);
            if ctrl.stop_requested.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                drop(jobs);
                cleanup_partial_file(&out_path);
                stopped_any.store(true, Ordering::SeqCst);
                break;
            }
            jobs.push(Job {
                output: item.output_path.clone(),
                child,
            });
        }

        let last_err = Arc::new(Mutex::new(String::new()));
        let reader = {
            let app = app.clone();
            let file_name = item.file_name.clone();
            let last_err = Arc::clone(&last_err);
            thread::spawn(move || {
                if let Some(stderr) = stderr {
                    read_ffmpeg_progress(app, file_name, stderr, last_err);
                }
            })
        };

        let wait = loop {
            if ctrl.stop_requested.load(Ordering::SeqCst) {
                if let Some(job) = lock_jobs(&ctrl.jobs).iter_mut().find(|j| j.output == item.output_path) {
                    let _ = job.child.kill();
                }
                break Wait::Stopped;
            }
            let polled = lock_jobs(&ctrl.jobs)
                .iter_mut()
                .find(|j| j.output == item.output_path)
                .and_then(|j| j.child.try_wait().ok().flatten());
            if let Some(status) = polled {
                break Wait::Done(status);
            }
            thread::sleep(Duration::from_millis(40));
        };

        let _ = reader.join();

        match wait {
            Wait::Stopped => {
                if let Some(mut job) = take_job(&ctrl, &item.output_path) {
                    let _ = job.child.wait();
                }
                cleanup_partial_file(&out_path);
                stopped_any.store(true, Ordering::SeqCst);
                break;
            }
            Wait::Done(status) => {
                let _ = take_job(&ctrl, &item.output_path);
                if ctrl.stop_requested.load(Ordering::SeqCst) && !(status.success() && is_already_converted(&out_path)) {
                    cleanup_partial_file(&out_path);
                    stopped_any.store(true, Ordering::SeqCst);
                    break;
                }
                if status.success() && is_already_converted(&out_path) {
                    let n = processed.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = app.emit(
                        "conversion-event",
                        ConversionEvent::FileDone {
                            file_name: item.file_name,
                            processed: n,
                        },
                    );
                } else {
                    cleanup_partial_file(&out_path);
                    let n = processed.fetch_add(1, Ordering::SeqCst) + 1;
                    let reason = last_err
                        .lock()
                        .ok()
                        .map(|g| g.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("ffmpeg 退出异常 ({status})"));
                    let _ = app.emit(
                        "conversion-event",
                        ConversionEvent::FileError {
                            file_name: item.file_name,
                            reason,
                            processed: n,
                        },
                    );
                }
            }
        }
    }
}

#[tauri::command]
fn check_ffmpeg() -> FfmpegCheckResult {
    match find_ffmpeg() {
        Some(path) => FfmpegCheckResult {
            available: true,
            path: Some(path),
        },
        None => FfmpegCheckResult {
            available: false,
            path: None,
        },
    }
}

#[tauri::command]
fn pick_folder() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("选择视频文件夹")
        .pick_folder()
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
fn scan_videos(folder: String) -> Result<Vec<VideoItem>, String> {
    scan_directory_videos(Path::new(&folder))
}

#[tauri::command]
fn open_audio_folder(folder: String) -> Result<(), String> {
    let audio_dir = PathBuf::from(&folder).join("audio");
    if !audio_dir.is_dir() {
        return Err("audio 目录尚未生成".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(&audio_dir)
            .spawn()
            .map_err(|e| format!("打开 audio 目录失败: {e}"))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&audio_dir)
            .spawn()
            .map_err(|e| format!("打开 audio 目录失败: {e}"))?;
        return Ok(());
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(&audio_dir)
            .spawn()
            .map_err(|e| format!("打开 audio 目录失败: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
fn stop_conversion(control: State<'_, Arc<ConversionControl>>) {
    control.stop_requested.store(true, Ordering::SeqCst);
    let mut jobs = lock_jobs(&control.jobs);
    for job in jobs.iter_mut() {
        let _ = job.child.kill();
    }
}

#[tauri::command]
fn start_conversion(
    app: AppHandle,
    folder: String,
    control: State<'_, Arc<ConversionControl>>,
) -> Result<(), String> {
    if control
        .running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("已有转换在进行".to_string());
    }

    let fail = |msg: String| -> Result<(), String> {
        control.running.store(false, Ordering::SeqCst);
        Err(msg)
    };

    let ffmpeg_bin = match find_ffmpeg() {
        Some(path) => path,
        None => return fail("未找到 ffmpeg，请先安装后再试".to_string()),
    };

    let folder_path = PathBuf::from(&folder);
    let videos = match scan_directory_videos(&folder_path) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let pending: Vec<VideoItem> = videos.into_iter().filter(|v| !v.converted).collect();
    if pending.is_empty() {
        return fail("没有待转换的视频".to_string());
    }

    let audio_dir = folder_path.join("audio");
    if let Err(e) = fs::create_dir_all(&audio_dir) {
        return fail(format!("创建 audio 目录失败: {e}"));
    }

    control.stop_requested.store(false, Ordering::SeqCst);
    let ctrl = Arc::clone(&control);
    let total = pending.len();
    let cores = thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    let workers = cores.clamp(1, MAX_WORKERS).min(total).max(1);

    thread::spawn(move || {
        let _ = app.emit("conversion-event", ConversionEvent::Started { total });
        let queue = Arc::new(Mutex::new(pending));
        let processed = Arc::new(AtomicUsize::new(0));
        let stopped_any = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::with_capacity(workers);

        for _ in 0..workers {
            handles.push(thread::spawn({
                let app = app.clone();
                let ffmpeg_bin = ffmpeg_bin.clone();
                let ctrl = Arc::clone(&ctrl);
                let queue = Arc::clone(&queue);
                let processed = Arc::clone(&processed);
                let stopped_any = Arc::clone(&stopped_any);
                move || conversion_worker(app, ffmpeg_bin, ctrl, queue, processed, stopped_any)
            }));
        }

        for handle in handles {
            let _ = handle.join();
        }

        let stopped = ctrl.stop_requested.load(Ordering::SeqCst) || stopped_any.load(Ordering::SeqCst);
        let _ = app.emit("conversion-event", ConversionEvent::Finished { stopped });
        ctrl.running.store(false, Ordering::SeqCst);
        ctrl.stop_requested.store(false, Ordering::SeqCst);
    });

    Ok(())
}

#[cfg(target_os = "windows")]
fn show_startup_error_windows(message: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut core::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            utype: u32,
        ) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    let text = to_wide(message);
    let caption = to_wide("Sonveil · 揭声启动异常");
    unsafe {
        // MB_OK | MB_ICONERROR = 0x00000010
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), 0x00000010);
    }
}

fn record_and_report_startup_error(err: &str) {
    if let Ok(mut exe_path) = std::env::current_exe() {
        exe_path.set_extension("startup-error.log");
        let _ = fs::write(&exe_path, format!("{err}\n"));
    }
    #[cfg(target_os = "windows")]
    show_startup_error_windows(err);
    eprintln!("{err}");
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        record_and_report_startup_error(&format!("程序发生未捕获异常: {info}"));
    }));

    let control = Arc::new(ConversionControl::default());

    let built = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(control)
        .invoke_handler(tauri::generate_handler![
            check_ffmpeg,
            pick_folder,
            scan_videos,
            open_audio_folder,
            start_conversion,
            stop_conversion
        ])
        .build(tauri::generate_context!());

    let app = match built {
        Ok(app) => app,
        Err(e) => {
            record_and_report_startup_error(&format!(
                "初始化窗口或 WebView2 失败: {e}\n请确认已安装 Microsoft Edge WebView2 运行时（Evergreen Standalone Installer）。"
            ));
            return;
        }
    };

    app.run(|_app_handle, _event| {});
}

#[cfg(test)]
mod tests {
    use super::{extract_duration, extract_time_and_speed, parse_clock};

    #[test]
    fn parses_clock_and_progress_line() {
        assert_eq!(parse_clock("01:53:06.20"), Some(6786.20));
        assert_eq!(
            extract_duration("  Duration: 01:53:06.20, start: 0.000000, bitrate: 2423 kb/s"),
            Some(6786.20)
        );
        let line = "size=    925KiB time=00:01:00.00 bitrate= 126.2kbits/s speed= 220x";
        assert_eq!(extract_time_and_speed(line), Some((60.0, 220.0)));
    }
}
