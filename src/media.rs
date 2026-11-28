use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use walkdir::WalkDir;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "gif", "tiff", "tif"];
const HEIC_EXTENSIONS: &[&str] = &["heic", "heif"];
const LIVE_VIDEO_EXTENSIONS: &[&str] = &["mov", "mp4"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaItem {
    pub display_name: String,
    pub still_path: Option<PathBuf>,
    pub live_video_path: Option<PathBuf>,
    pub is_live_photo: bool,
}

impl MediaItem {
    pub fn primary_path(&self) -> Option<&Path> {
        self.still_path
            .as_deref()
            .or(self.live_video_path.as_deref())
    }
}

#[derive(Debug, Clone)]
pub struct FfmpegInfo {
    pub path: PathBuf,
    pub supports_hevc: bool,
}

/// Scans all selected folders and automatically pairs Apple Live Photos
/// (same directory + matching filename stem: e.g. IMG_001.HEIC + IMG_001.MOV,
/// IMG_001.JPG + IMG_001.MOV, or Apple edited IMG_E001.JPG + IMG_001.MOV).
pub fn scan_folders(folders: &[PathBuf], recursive: bool) -> Vec<MediaItem> {
    // Key: (parent_dir, lowercase_stem) -> (still, video)
    let mut grouped: HashMap<(PathBuf, String), (Option<PathBuf>, Option<PathBuf>)> = HashMap::new();

    for folder in folders {
        if !folder.exists() {
            continue;
        }
        let walker = if recursive {
            WalkDir::new(folder).follow_links(true)
        } else {
            WalkDir::new(folder).max_depth(1).follow_links(true)
        };

        for entry in walker.into_iter().filter_map(|e| e.ok()) {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            let ext_lower = ext.to_ascii_lowercase();
            let is_img = IMAGE_EXTENSIONS.contains(&ext_lower.as_str())
                || HEIC_EXTENSIONS.contains(&ext_lower.as_str());
            let is_vid = LIVE_VIDEO_EXTENSIONS.contains(&ext_lower.as_str());

            if !is_img && !is_vid {
                continue;
            }

            let Some(parent) = path.parent() else {
                continue;
            };
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            // Skip hidden macOS resource fork files like ._IMG_1234.JPG
            if stem.starts_with("._") {
                continue;
            }

            let key = (parent.to_path_buf(), stem.to_ascii_lowercase());
            let entry_slot = grouped.entry(key).or_insert((None, None));
            if is_img {
                // Prefer standard image format if both JPG and HEIC exist with same stem
                if entry_slot.0.is_none() || IMAGE_EXTENSIONS.contains(&ext_lower.as_str()) {
                    entry_slot.0 = Some(path.to_path_buf());
                }
            } else if is_vid {
                // Prefer .mov over .mp4 if both exist
                if entry_slot.1.is_none() || ext_lower == "mov" {
                    entry_slot.1 = Some(path.to_path_buf());
                }
            }
        }
    }

    // Handle Apple edited Live Photos: e.g. IMG_E1234.JPG with unpaired IMG_1234.MOV
    let edited_keys: Vec<(PathBuf, String)> = grouped
        .iter()
        .filter_map(|((dir, stem), (still, vid))| {
            if still.is_some() && vid.is_none() && stem.starts_with("img_e") {
                Some((dir.clone(), stem.clone()))
            } else {
                None
            }
        })
        .collect();

    for (dir, edited_stem) in edited_keys {
        let base_stem = format!("img_{}", &edited_stem["img_e".len()..]);
        let base_key = (dir.clone(), base_stem);
        let fallback_mov = grouped
            .get(&base_key)
            .and_then(|(s, v)| if s.is_none() { v.clone() } else { None });
        if let Some(mov_path) = fallback_mov {
            grouped.remove(&base_key);
            if let Some(slot) = grouped.get_mut(&(dir, edited_stem)) {
                slot.1 = Some(mov_path);
            }
        }
    }

    let mut items: Vec<MediaItem> = grouped
        .into_iter()
        .filter_map(|((_parent, _stem), (still, mov))| {
            let is_live_photo = mov.is_some();
            let display_name = still
                .as_ref()
                .or(mov.as_ref())
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Unbekannt")
                .to_string();

            if still.is_none() && mov.is_none() {
                return None;
            }

            Some(MediaItem {
                display_name,
                still_path: still,
                live_video_path: mov,
                is_live_photo,
            })
        })
        .collect();

    items.sort_by(|a, b| {
        a.primary_path()
            .cmp(&b.primary_path())
            .then_with(|| a.display_name.cmp(&b.display_name))
    });

    items
}

fn check_ffmpeg_candidate(path: &Path) -> Option<FfmpegInfo> {
    let mut cmd = Command::new(path);
    cmd.arg("-decoders")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let supports_hevc = stdout.contains(" hevc ");
    Some(FfmpegInfo {
        path: path.to_path_buf(),
        supports_hevc,
    })
}

/// Finds the best available FFmpeg binary, strongly preferring a modern build with HEVC
/// (and QuickTime autorotate) support over older builds in PATH.
pub fn find_best_ffmpeg() -> Option<FfmpegInfo> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let bin_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

    // 1. Alongside the executable
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local = dir.join(bin_name);
            if local.exists() {
                candidates.push(local);
            }
        }
    }

    // 2. All entries in PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin_name);
            if candidate.exists() && !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
    }

    // 3. Common installation locations (Windows / macOS / Linux)
    #[cfg(windows)]
    {
        let extra = [
            r"C:\ffmpeg\bin\ffmpeg.exe",
            r"C:\Program Files\ffmpeg\bin\ffmpeg.exe",
            r"C:\Program Files\Shutter Encoder\Library\ffmpeg.exe",
            r"C:\Program Files\Walksnail OSD Tool\ffmpeg\ffmpeg.exe",
            r"C:\Program Files (x86)\ClipGrab\ffmpeg.exe",
            r"C:\ProgramData\chocolatey\bin\ffmpeg.exe",
        ];
        for p in extra {
            let pb = PathBuf::from(p);
            if pb.exists() && !candidates.contains(&pb) {
                candidates.push(pb);
            }
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            let winget = PathBuf::from(&local_app).join(r"Microsoft\WinGet\Links\ffmpeg.exe");
            if winget.exists() && !candidates.contains(&winget) {
                candidates.push(winget);
            }
        }
    }

    #[cfg(not(windows))]
    {
        for p in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"] {
            let pb = PathBuf::from(p);
            if pb.exists() && !candidates.contains(&pb) {
                candidates.push(pb);
            }
        }
    }

    let mut fallback: Option<FfmpegInfo> = None;
    for cand in candidates {
        if let Some(info) = check_ffmpeg_candidate(&cand) {
            if info.supports_hevc {
                return Some(info);
            }
            if fallback.is_none() {
                fallback = Some(info);
            }
        }
    }

    // Last resort: bare "ffmpeg" command
    if fallback.is_none() {
        return check_ffmpeg_candidate(Path::new("ffmpeg"));
    }

    fallback
}

#[derive(Clone)]
pub struct DecodedFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub struct DecodedMedia {
    pub item_index: usize,
    pub still: Option<DecodedFrame>,
    pub live_frames: Vec<DecodedFrame>,
    pub live_fps: f32,
}

pub struct LoadRequest {
    pub item_index: usize,
    pub item: MediaItem,
    pub decode_live_photo: bool,
    pub max_dim: u32,
}

pub struct MediaLoader {
    tx: Sender<LoadRequest>,
    rx: Receiver<DecodedMedia>,
    pub ffmpeg_available: bool,
    pub ffmpeg_supports_hevc: bool,
}

impl MediaLoader {
    pub fn new() -> Self {
        let ffmpeg_info = find_best_ffmpeg();
        let ffmpeg_available = ffmpeg_info.is_some();
        let ffmpeg_supports_hevc = ffmpeg_info
            .as_ref()
            .map(|f| f.supports_hevc)
            .unwrap_or(false);
        let (req_tx, req_rx) = mpsc::channel::<LoadRequest>();
        let (res_tx, res_rx) = mpsc::channel::<DecodedMedia>();

        thread::spawn(move || {
            while let Ok(req) = req_rx.recv() {
                let decoded = decode_media_item(&req, ffmpeg_info.as_ref());
                if res_tx.send(decoded).is_err() {
                    break;
                }
            }
        });

        Self {
            tx: req_tx,
            rx: res_rx,
            ffmpeg_available,
            ffmpeg_supports_hevc,
        }
    }

    pub fn request_load(&self, req: LoadRequest) {
        let _ = self.tx.send(req);
    }

    pub fn try_recv(&self) -> Option<DecodedMedia> {
        self.rx.try_recv().ok()
    }
}

fn decode_media_item(req: &LoadRequest, ffmpeg: Option<&FfmpegInfo>) -> DecodedMedia {
    let mut still = None;

    if let Some(ref still_path) = req.item.still_path {
        let ext = still_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if HEIC_EXTENSIONS.contains(&ext.as_str()) {
            if let Some(ff) = ffmpeg {
                still = decode_single_frame_ffmpeg(ff, still_path, req.max_dim);
            }
        } else {
            still = decode_standard_image(still_path, req.max_dim);
        }
    }

    let mut live_frames = Vec::new();
    let live_fps = 24.0;

    if req.decode_live_photo {
        if let Some(ref mov_path) = req.item.live_video_path {
            if let Some(ff) = ffmpeg {
                live_frames =
                    decode_live_video_ffmpeg(ff, mov_path, req.max_dim.min(1280), live_fps);
            }
        }
    }

    // If it was a standalone .MOV with no still image, use the middle decoded frame as still fallback
    if still.is_none() && !live_frames.is_empty() {
        let mid = live_frames.len() / 2;
        still = Some(live_frames[mid].clone());
    } else if still.is_none() {
        if let (Some(ref mov_path), Some(ff)) = (&req.item.live_video_path, ffmpeg) {
            still = decode_single_frame_ffmpeg(ff, mov_path, req.max_dim);
        }
    }

    DecodedMedia {
        item_index: req.item_index,
        still,
        live_frames,
        live_fps,
    }
}

fn read_exif_orientation(path: &Path) -> u32 {
    let Ok(file) = File::open(path) else {
        return 1;
    };
    let mut reader = BufReader::new(file);
    let Ok(exif_data) = exif::Reader::new().read_from_container(&mut reader) else {
        return 1;
    };
    exif_data
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1)
}

fn decode_standard_image(path: &Path, max_dim: u32) -> Option<DecodedFrame> {
    let mut img = image::open(path).ok()?;

    // Apply EXIF orientation (important for iPhone / camera portrait & upside-down photos)
    let orientation = read_exif_orientation(path);
    img = match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    };

    if img.width() > max_dim || img.height() > max_dim {
        img = img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle);
    }

    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some(DecodedFrame {
        width: w as usize,
        height: h as usize,
        rgba: rgba.into_raw(),
    })
}

/// For legacy FFmpeg builds (pre-2015, without autorotate), inspect rotation metadata from stderr.
fn detect_legacy_rotation_filter(ffmpeg: &Path, path: &Path) -> Option<&'static str> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-i"]).arg(path).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("rotate") {
            let deg = rest.trim_start_matches(|c: char| c == ':' || c.is_whitespace());
            if deg.starts_with("90") {
                return Some("transpose=1");
            } else if deg.starts_with("180") || deg.starts_with("-180") {
                return Some("hflip,vflip");
            } else if deg.starts_with("270") || deg.starts_with("-90") {
                return Some("transpose=2");
            }
        }
    }
    None
}

fn decode_single_frame_ffmpeg(
    ffmpeg: &FfmpegInfo,
    path: &Path,
    max_dim: u32,
) -> Option<DecodedFrame> {
    let mut filters = Vec::new();
    if !ffmpeg.supports_hevc {
        if let Some(rot) = detect_legacy_rotation_filter(&ffmpeg.path, path) {
            filters.push(rot.to_string());
        }
    }
    filters.push(format!(
        "scale='min({d},iw)':'min({d},ih)':force_original_aspect_ratio=decrease",
        d = max_dim
    ));
    filters.push("format=rgba".to_string());
    let vf = filters.join(",");

    let mut cmd = Command::new(&ffmpeg.path);
    cmd.args(["-v", "error", "-err_detect", "ignore_err", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-frames:v",
            "1",
            "-vf",
            &vf,
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }

    let img = image::load_from_memory(&output.stdout).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some(DecodedFrame {
        width: w as usize,
        height: h as usize,
        rgba: rgba.into_raw(),
    })
}

/// Decodes an Apple Live Photo .MOV clip (capped at 4.5s) into RGBA frames via ffmpeg.
fn decode_live_video_ffmpeg(
    ffmpeg: &FfmpegInfo,
    path: &Path,
    max_dim: u32,
    fps: f32,
) -> Vec<DecodedFrame> {
    // First probe the exact auto-rotated, scaled dimensions via a single PNG frame
    let Some(first) = decode_single_frame_ffmpeg(ffmpeg, path, max_dim) else {
        return Vec::new();
    };
    let w = first.width;
    let h = first.height;
    let frame_bytes = w * h * 4;
    if frame_bytes == 0 {
        return Vec::new();
    }

    let mut filters = Vec::new();
    if !ffmpeg.supports_hevc {
        if let Some(rot) = detect_legacy_rotation_filter(&ffmpeg.path, path) {
            filters.push(rot.to_string());
        }
    }
    filters.push(format!("fps={}", fps));
    filters.push(format!("scale={}:{}", w, h));
    filters.push("format=rgba".to_string());
    let vf = filters.join(",");

    let mut cmd = Command::new(&ffmpeg.path);
    cmd.args(["-v", "error", "-err_detect", "ignore_err", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-t",
            "4.5",
            "-vf",
            &vf,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    if !output.status.success() || output.stdout.len() < frame_bytes {
        return Vec::new();
    }

    // Cap at 110 frames (~4.5s at 24fps) to keep RAM bounded
    let max_frames = 110;
    let total_frames = (output.stdout.len() / frame_bytes).min(max_frames);
    let mut frames = Vec::with_capacity(total_frames);

    for i in 0..total_frames {
        let start = i * frame_bytes;
        let end = start + frame_bytes;
        frames.push(DecodedFrame {
            width: w,
            height: h,
            rgba: output.stdout[start..end].to_vec(),
        });
    }

    frames
}
