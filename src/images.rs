//! Image file handling: type detection and saving without overwriting.

use crate::util::{Res, clean, file_error, new_id, usage};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const MAX_IMAGE_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_COUNT: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpeg",
            Format::Webp => "webp",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg => "image/jpeg",
            Format::Webp => "image/webp",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            other => other.name(),
        }
    }

    fn from_extension(ext: &str) -> Option<Format> {
        match ext.to_ascii_lowercase().as_str() {
            "png" => Some(Format::Png),
            "jpg" | "jpeg" => Some(Format::Jpeg),
            "webp" => Some(Format::Webp),
            _ => None,
        }
    }

    /// Detects the type from the leading bytes.
    pub fn sniff(bytes: &[u8]) -> Option<Format> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Format::Png)
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            Some(Format::Jpeg)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some(Format::Webp)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone)]
pub struct Image {
    pub bytes: Vec<u8>,
    pub format: Format,
}

impl Image {
    /// Such as `1024x1536`. Other formats keep it in places that vary.
    pub fn png_size(&self) -> Option<String> {
        if self.format != Format::Png {
            return None;
        }
        let number = |at: usize| {
            let bytes = self.bytes.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_be_bytes(bytes))
        };
        Some(format!("{}x{}", number(16)?, number(20)?))
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Option<Image> {
        Format::sniff(&bytes).map(|format| Image { bytes, format })
    }

    /// Like `from_bytes`, but also rejects damaged and cut-off files. Used for results, so
    /// that a broken one never replaces a good file.
    pub fn complete(bytes: Vec<u8>) -> Option<Image> {
        Image::from_bytes(bytes).filter(|image| match image.format {
            Format::Png => png_is_complete(&image.bytes),
            Format::Jpeg => jpeg_is_complete(&image.bytes),
            Format::Webp => webp_is_complete(&image.bytes),
        })
    }

    pub fn read_result(path: &Path) -> Res<Image> {
        Image::complete(Image::read(path)?.bytes)
            .ok_or_else(|| file_error(format!("{} is damaged or incomplete", path.display())))
    }

    pub fn read(path: &Path) -> Res<Image> {
        let shown = path.display();
        let fail = |e: std::io::Error| file_error(format!("cannot read {shown}: {e}"));
        let meta = std::fs::metadata(path).map_err(fail)?;
        if !meta.is_file() {
            return Err(file_error(format!("{shown} is not a regular file")));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(fail)?
            .take(MAX_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(fail)?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return Err(file_error(format!("{shown} is larger than 100 MB")));
        }
        Image::from_bytes(bytes)
            .ok_or_else(|| file_error(format!("{shown} is not a PNG, JPEG or WebP image")))
    }
}

/// Walks the chunks, checks their checksums and looks for pixel data and the end mark.
fn png_is_complete(bytes: &[u8]) -> bool {
    let mut rest = &bytes[8..];
    let mut has_data = false;
    while let Some((head, tail)) = rest.split_at_checked(8) {
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind = &head[4..8];
        let Some((data, tail)) = tail.split_at_checked(length) else {
            return false;
        };
        let Some((sum, tail)) = tail.split_at_checked(4) else {
            return false;
        };
        if crc32(&[kind, data]).to_be_bytes() != sum {
            return false;
        }
        match kind {
            b"IDAT" => has_data = true,
            b"IEND" => return has_data,
            _ => {}
        }
        rest = tail;
    }
    false
}

fn crc32(parts: &[&[u8]]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut value = i as u32;
            let mut bit = 0;
            while bit < 8 {
                value = if value & 1 == 1 {
                    0xedb8_8320 ^ (value >> 1)
                } else {
                    value >> 1
                };
                bit += 1;
            }
            table[i] = value;
            i += 1;
        }
        table
    };
    !parts.iter().copied().flatten().fold(!0, |crc, byte| {
        TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize] ^ (crc >> 8)
    })
}

/// Walks the segments up to the scan data, then looks for the end mark.
fn jpeg_is_complete(bytes: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[0xff, marker, high, low]) = bytes.get(at..at + 4) {
        if marker == 0xff {
            at += 1; // fill byte
            continue;
        }
        at += 2 + usize::from(u16::from_be_bytes([high, low]));
        if marker == 0xda {
            return bytes
                .get(at..)
                .is_some_and(|scan| scan.windows(2).any(|w| w == [0xff, 0xd9]));
        }
    }
    false
}

/// Checks that the container is as long as it says and holds image data.
fn webp_is_complete(bytes: &[u8]) -> bool {
    let size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let Some(mut rest) = bytes.get(12..size.saturating_add(8)) else {
        return false;
    };
    while let Some((head, tail)) = rest.split_at_checked(8) {
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some((data, tail)) = tail.split_at_checked(length) else {
            return false;
        };
        if [b"VP8 ", b"VP8L", b"ANMF"]
            .iter()
            .any(|kind| head.starts_with(*kind))
        {
            return !data.is_empty();
        }
        rest = tail.get(length % 2..).unwrap_or_default();
    }
    false
}

/// Where results go. Created before any request so that path problems are found for free.
#[derive(Debug, Clone)]
pub struct Target {
    dir: PathBuf,
    stem: String,
    extension: String,
    pub format: Format,
    pub overwrite: bool,
}

impl Target {
    pub fn plan(out: &Path, format: Option<Format>, count: u32, overwrite: bool) -> Res<Target> {
        let name = out
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| usage("--out must end with a file name"))?;
        if out.is_dir() || out.as_os_str().to_string_lossy().ends_with(['/', '\\']) {
            return Err(usage("--out must be a file, not a directory"));
        }
        let (stem, extension) = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => (stem, Some(ext)),
            _ => (name, None),
        };
        let from_ext = match extension {
            Some(ext) => Some(Format::from_extension(ext).ok_or_else(|| {
                usage(format!(
                    "--out has the unsupported extension '.{}'; use .png, .jpg or .webp",
                    ext.escape_debug()
                ))
            })?),
            None => None,
        };
        let format = match (format, from_ext) {
            (Some(a), Some(b)) if a != b => {
                return Err(usage(format!(
                    "--format {} does not match the extension of --out",
                    a.name()
                )));
            }
            (a, b) => a.or(b).unwrap_or(Format::Png),
        };
        let absolute = std::path::absolute(out)
            .map_err(|e| usage(format!("cannot resolve {}: {e}", out.display())))?;
        let dir = absolute
            .parent()
            .ok_or_else(|| usage("--out has no parent directory"))?
            .to_path_buf();
        let target = Target {
            dir,
            stem: stem.to_string(),
            extension: extension.unwrap_or(format.extension()).to_string(),
            format,
            overwrite,
        };
        if !overwrite {
            for path in target.paths(count) {
                if path.symlink_metadata().is_ok() {
                    return Err(file_error(format!(
                        "{} already exists; choose another name or pass --overwrite",
                        path.display()
                    )));
                }
            }
        }
        Ok(target)
    }

    /// Creates the directory and proves it is writable.
    pub fn prepare(&self) -> Res<()> {
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| self.temp_file().map(drop))
            .map_err(|e| file_error(format!("cannot write to {}: {e}", self.dir.display())))
    }

    /// The name as the user gave it, before numbering.
    pub fn requested(&self) -> PathBuf {
        self.dir.join(format!("{}.{}", self.stem, self.extension))
    }

    pub fn paths(&self, count: u32) -> Vec<PathBuf> {
        (1..=count)
            .map(|i| {
                let stem = self.numbered(i, count);
                self.dir.join(format!("{stem}.{}", self.extension))
            })
            .collect()
    }

    fn numbered(&self, index: u32, count: u32) -> String {
        if count == 1 {
            self.stem.clone()
        } else {
            format!("{}-{index}", self.stem)
        }
    }

    fn temp_file(&self) -> std::io::Result<tempfile::NamedTempFile> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(".image-bridge-").suffix(".part");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Subject to the umask, like any file the user creates.
            builder.permissions(std::fs::Permissions::from_mode(0o666));
        }
        builder.tempfile_in(&self.dir)
    }

    /// Saves every image. An image that was already paid for is never dropped: name
    /// collisions get a suffix, and other failures fall back to `recovery_dir`.
    pub fn save(&self, images: &[Image], count: u32, recovery_dir: &Path) -> Res<Saved> {
        let mut saved = Saved::default();
        let named = self.paths(count);
        let count = count.max(images.len() as u32);
        let mut failures = Vec::new();
        for (i, image) in images.iter().enumerate() {
            let stem = self.numbered(i as u32 + 1, count);
            let extension = if image.format == self.format {
                self.extension.clone()
            } else {
                saved.warnings.push(format!(
                    "the provider returned {} instead of {}; the file extension was adjusted",
                    image.format.name(),
                    self.format.name()
                ));
                image.format.extension().to_string()
            };
            // --overwrite covers the names the user could foresee, nothing else.
            let wanted = self.dir.join(format!("{stem}.{extension}"));
            let replace = self.overwrite && named.contains(&wanted);
            match self.save_one(&stem, &extension, &image.bytes, replace) {
                Ok(path) => {
                    if path != wanted {
                        saved.warnings.push(format!(
                            "the requested name was taken; saved as {}",
                            path.display()
                        ));
                    }
                    saved.paths.push(path);
                }
                Err(e) => {
                    let rescued = keep(recovery_dir, &format!("{stem}.{extension}"), &image.bytes);
                    let detail = clean(&e.to_string(), &[]);
                    failures.push(match rescued {
                        Ok(rescue) => format!(
                            "could not save to {} ({detail}); the image was kept at {}",
                            self.dir.display(),
                            rescue.display()
                        ),
                        Err(e2) => format!(
                            "could not save to {} ({detail}) or to {} ({e2})",
                            self.dir.display(),
                            recovery_dir.display()
                        ),
                    });
                }
            }
        }
        if failures.is_empty() {
            return Ok(saved);
        }
        let mut fail = file_error(failures.join("; "));
        fail.extra = serde_json::json!({ "files": saved.paths });
        Err(fail)
    }

    fn save_one(
        &self,
        stem: &str,
        extension: &str,
        bytes: &[u8],
        replace: bool,
    ) -> std::io::Result<PathBuf> {
        let mut file = self.temp_file()?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        let path = self.dir.join(format!("{stem}.{extension}"));
        if replace {
            file.persist(&path).map_err(|e| e.error)?;
            return Ok(path);
        }
        let mut candidate = path;
        for attempt in 2..1000 {
            match file.persist_noclobber(&candidate) {
                Ok(_) => return Ok(candidate),
                Err(e) if candidate.symlink_metadata().is_ok() => {
                    file = e.file;
                    candidate = self.dir.join(format!("{stem}-{attempt}.{extension}"));
                }
                Err(e) => return Err(e.error),
            }
        }
        Err(std::io::Error::other("no free file name"))
    }
}

/// Puts data that may have been paid for into the recovery folder under a fresh name.
pub fn keep(recovery_dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(recovery_dir)?;
    let path = recovery_dir.join(format!("{}-{name}", new_id()));
    std::fs::File::create_new(&path)?.write_all(bytes)?;
    Ok(path)
}

#[derive(Debug, Default)]
pub struct Saved {
    pub paths: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";
    const JPEG: &[u8] = b"\xff\xd8\xff\xe0rest";

    fn image(bytes: &[u8]) -> Image {
        Image::from_bytes(bytes.to_vec()).unwrap()
    }

    #[test]
    fn damaged_results_are_recognised() {
        let png = include_bytes!("../assets/mock.png").to_vec();
        let jpeg = b"\xff\xd8\xff\xe0\0\x04ab\xff\xda\0\x02scan\xff\xd9".to_vec();
        let webp = b"RIFF\x10\0\0\0WEBPVP8L\x04\0\0\0abcd".to_vec();
        for good in [png, jpeg, webp] {
            assert!(Image::complete(good.clone()).is_some());
            for length in [12, good.len() / 2, good.len() - 1] {
                assert!(Image::complete(good[..length].to_vec()).is_none());
            }
        }
        let mut flipped = include_bytes!("../assets/mock.png").to_vec();
        flipped[100] ^= 1;
        assert!(Image::complete(flipped).is_none());
    }

    #[test]
    fn plans_format_and_refuses_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("a.jpg");
        let target = Target::plan(&out, None, 1, false).unwrap();
        assert_eq!(target.format, Format::Jpeg);
        assert!(Target::plan(&out, Some(Format::Png), 1, false).is_err());
        assert!(Target::plan(&dir.path().join("a.exe"), None, 1, false).is_err());
        assert!(Target::plan(dir.path(), None, 1, false).is_err());
        std::fs::write(&out, "mine").unwrap();
        assert!(Target::plan(&out, None, 1, false).is_err());
        assert!(Target::plan(&out, None, 1, true).is_ok());
        std::fs::write(dir.path().join("b-2.png"), "mine").unwrap();
        assert!(Target::plan(&dir.path().join("b.png"), None, 3, false).is_err());
    }

    #[test]
    fn late_collision_keeps_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("a.png");
        let target = Target::plan(&out, None, 1, false).unwrap();
        std::fs::write(&out, "mine").unwrap();
        let saved = target.save(&[image(PNG)], 1, dir.path()).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"mine");
        assert_eq!(saved.paths, [dir.path().join("a-2.png")]);
        assert_eq!(saved.warnings.len(), 1);
    }

    #[test]
    fn extension_follows_the_real_type() {
        let dir = tempfile::tempdir().unwrap();
        let target = Target::plan(&dir.path().join("a.png"), None, 1, false).unwrap();
        let saved = target.save(&[image(JPEG)], 1, dir.path()).unwrap();
        assert_eq!(saved.paths, [dir.path().join("a.jpg")]);
    }

    #[test]
    fn overwrite_covers_only_the_named_files() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", "a.jpg", "a-1.png"] {
            std::fs::write(dir.path().join(name), "mine").unwrap();
        }
        let target = Target::plan(&dir.path().join("a.png"), None, 1, true).unwrap();
        let saved = target.save(&[image(JPEG)], 1, dir.path()).unwrap();
        assert_eq!(saved.paths, [dir.path().join("a-2.jpg")]);
        // More images than requested use names the user never saw.
        target
            .save(&[image(PNG), image(PNG)], 1, dir.path())
            .unwrap();
        for name in ["a.png", "a.jpg", "a-1.png"] {
            assert_eq!(std::fs::read(dir.path().join(name)).unwrap(), b"mine");
        }
        target.save(&[image(PNG)], 1, dir.path()).unwrap();
        assert_eq!(std::fs::read(dir.path().join("a.png")).unwrap(), PNG);
    }

    #[test]
    fn failed_save_goes_to_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let target = Target::plan(&gone.join("a.png"), None, 1, false).unwrap();
        let recovery = dir.path().join("recovered");
        let images = [image(PNG), image(PNG)];
        let err = target.save(&images, 2, &recovery).unwrap_err();
        let kept: Vec<_> = std::fs::read_dir(&recovery).unwrap().flatten().collect();
        assert_eq!(kept.len(), 2);
        for file in kept {
            assert!(err.message.contains(file.file_name().to_str().unwrap()));
        }
    }
}
