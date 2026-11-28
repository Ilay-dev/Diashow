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
const LIVE_VIDEO_EXTENSIONS: &[&str] = &["mov"];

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

/// Scans all selected folders and automatically pairs Apple Live Photos
/// (same directory + matching filename stem: e.g. IMG_001.HEIC + IMG_001.MOV or IMG_001.JPG + IMG_001.MOV).
pub fn scan_folders(folders: &[PathBuf], recursive: bool) -> Vec<MediaItem> {
    // Key: (parent_dir, lowercase_stem)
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
            let is_mov = LIVE_VIDEO_EXTENSIONS.contains(&ext_lower.as_str());

            if !is_img && !is_mov {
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
                // Prefer non-HEIC if both JPG and HEIC exist with same stem, otherwise keep first
                if entry_slot.0.is_none() || IMAGE_EXTENSIONS.contains(&ext_lower.as_str()) {
                    entry_slot.0 = Some(path.to_path_buf());
                }
            } else if is_mov {
                entry_slot.1 = Some(path.to_path_buf());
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

pub fn find_ffmpeg() -> Option<PathBuf> {
    // 1. Check alongside executable
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
            let candidate = dir.join(local_name);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }

    // 2. Check PATH
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if cmd.status().map(|s| s.success()).unwrap_or(false) {
        return Some(PathBuf::from("ffmpeg"));
    }

    None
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
}

impl MediaLoader {
    pub fn new() -> Self {
        let ffmpeg_path = find_ffmpeg();
        let ffmpeg_available = ffmpeg_path.is_some();
        let (req_tx, req_rx) = mpsc::channel::<LoadRequest>();
        let (res_tx, res_rx) = mpsc::channel::<DecodedMedia>();

        thread::spawn(move || {
            while let Ok(req) = req_rx.recv() {
                let decoded = decode_media_item(&req, ffmpeg_path.as_deref());
                if res_tx.send(decoded).is_err() {
                    break;
                }
            }
        });

        Self {
            tx: req_tx,
            rx: res_rx,
            ffmpeg_available,
        }
    }

    pub fn request_load(&self, req: LoadRequest) {
        let _ = self.tx.send(req);
    }

    pub fn try_recv(&self) -> Option<DecodedMedia> {
        self.rx.try_recv().ok()
    }
}

fn decode_media_item(req: &LoadRequest, ffmpeg: Option<&Path>) -> DecodedMedia {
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
                live_frames = decode_live_video_ffmpeg(ff, mov_path, req.max_dim.min(1280), live_fps);
            }
        }
    }

    // If it was a standalone .MOV with no still image, use the first/middle decoded frame as still fallback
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

    // Apply EXIF orientation (important for iPhone / camera portrait photos)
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

fn decode_single_frame_ffmpeg(ffmpeg: &Path, path: &Path, max_dim: u32) -> Option<DecodedFrame> {
    let scale = format!(
        "scale='min({d},iw)':'min({d},ih)':force_original_aspect_ratio=decrease",
        d = max_dim
    );
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-v",
        "error",
        "-i",
    ])
    .arg(path)
    .args([
        "-frames:v",
        "1",
        "-vf",
        &scale,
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

/// Decodes a short Apple Live Photo .MOV clip (capped at 4.5s) into RGBA frames via ffmpeg.
fn decode_live_video_ffmpeg(
    ffmpeg: &Path,
    path: &Path,
    max_dim: u32,
    fps: f32,
) -> Vec<DecodedFrame> {
    // First probe the scaled dimensions using a single PNG frame so we know exact width & height
    let Some(first) = decode_single_frame_ffmpeg(ffmpeg, path, max_dim) else {
        return Vec::new();
    };
    let w = first.width;
    let h = first.height;
    let frame_bytes = w * h * 4;
    if frame_bytes == 0 {
        return Vec::new();
    }

    let vf = format!("fps={},scale={}:{}", fps, w, h);
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-v", "error", "-i"])
        .arg(path)
        .args([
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
