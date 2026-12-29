//! A provider-independent image request, validated locally before anything is sent.

use crate::images::{Format, Image, MAX_COUNT, Target};
use crate::util::{Res, sha256_hex, usage};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

const MAX_PROMPT_CHARS: usize = 32_000;
pub const MAX_INPUTS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Generate,
    Edit,
}

impl Operation {
    pub fn name(self) -> &'static str {
        match self {
            Operation::Generate => "generate",
            Operation::Edit => "edit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Background {
    Auto,
    Opaque,
    Transparent,
}

impl Background {
    pub fn name(self) -> &'static str {
        match self {
            Background::Auto => "auto",
            Background::Opaque => "opaque",
            Background::Transparent => "transparent",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Input {
    pub path: PathBuf,
    pub image: Image,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub operation: Operation,
    pub prompt: String,
    pub size: Option<String>,
    pub quality: Option<String>,
    pub background: Option<Background>,
    pub compression: Option<u8>,
    pub count: u32,
    pub inputs: Vec<Input>,
    pub mask: Option<Input>,
    pub target: Target,
}

impl Request {
    pub fn validate(&self) -> Res<()> {
        if self.prompt.trim().is_empty() {
            return Err(usage("the prompt is empty"));
        }
        if self.prompt.chars().count() > MAX_PROMPT_CHARS {
            return Err(usage("the prompt is longer than 32,000 characters"));
        }
        if !(1..=MAX_COUNT).contains(&self.count) {
            return Err(usage(format!("--count must be between 1 and {MAX_COUNT}")));
        }
        if self.operation == Operation::Edit && self.inputs.is_empty() {
            return Err(usage("edit needs at least one --image"));
        }
        if self.inputs.len() > MAX_INPUTS {
            return Err(usage("at most 16 input images are supported"));
        }
        if self
            .mask
            .as_ref()
            .is_some_and(|m| m.image.format != Format::Png)
        {
            return Err(usage("--mask must be a PNG with transparent areas"));
        }
        if let Some(size) = &self.size {
            parse_size(size)?;
        }
        if let Some(quality) = &self.quality
            && !(1..=20).contains(&quality.len())
        {
            return Err(usage("--quality is not valid"));
        }
        let format = self.target.format;
        if self.background == Some(Background::Transparent) && format == Format::Jpeg {
            return Err(usage("a transparent background needs PNG or WebP output"));
        }
        if self.compression.is_some() && format == Format::Png {
            return Err(usage("--compression only applies to JPEG and WebP output"));
        }
        Ok(())
    }

    /// Identifies "the same request", whichever provider or output path is used.
    pub fn fingerprint(&self) -> String {
        let hashes = |inputs: &[Input]| -> Vec<String> {
            inputs.iter().map(|i| sha256_hex(&i.image.bytes)).collect()
        };
        let key = json!([
            self.operation.name(),
            self.prompt,
            self.options(),
            hashes(&self.inputs),
            hashes(self.mask.as_slice()),
        ]);
        sha256_hex(key.to_string().as_bytes())[..16].to_string()
    }

    /// Options shared by the HTTP body, the adapter request and the handoff output.
    pub fn options(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("n".into(), json!(self.count));
        map.insert("output_format".into(), json!(self.target.format.name()));
        if let Some(size) = &self.size {
            map.insert("size".into(), json!(size));
        }
        if let Some(quality) = &self.quality {
            map.insert("quality".into(), json!(quality));
        }
        if let Some(background) = self.background {
            map.insert("background".into(), json!(background.name()));
        }
        if let Some(compression) = self.compression {
            map.insert("output_compression".into(), json!(compression));
        }
        map
    }
}

/// Returns `None` for `auto`.
fn parse_size(size: &str) -> Res<Option<(u32, u32)>> {
    if size == "auto" {
        return Ok(None);
    }
    size.split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .map(Some)
        .ok_or_else(|| usage("--size must be 'auto' or WIDTHxHEIGHT, for example 1536x1024"))
}

/// The model behind a name such as `my-account/gpt-image-2`. Proxies choose an account by the part
/// in front and send the rest.
pub fn base_model(model: &str) -> &str {
    model.rsplit('/').next().unwrap_or(model)
}

/// Published limits of gpt-image-2, 2.5 and 2.6. Other models are left to the server.
pub fn check_size_for_model(size: Option<&str>, model: &str) -> Res<()> {
    let Some((w, h)) = size.map(parse_size).transpose()?.flatten() else {
        return Ok(());
    };
    if !base_model(model).starts_with("gpt-image-2") {
        return Ok(());
    }
    let (long, short) = (w.max(h) as u64, w.min(h) as u64);
    let pixels = long * short;
    let problem = if w % 16 != 0 || h % 16 != 0 {
        "both edges must be multiples of 16"
    } else if long > 3840 {
        "no edge may exceed 3840"
    } else if long > short * 3 {
        "the aspect ratio may not exceed 3:1"
    } else if !(655_360..=8_294_400).contains(&pixels) {
        "the total must be between 655,360 and 8,294,400 pixels"
    } else {
        return Ok(());
    };
    Err(usage(format!(
        "--size {w}x{h} is not accepted by {model}: {problem}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_limits() {
        for ok in ["auto", "1024x1024", "3840x2160", "1536x512", "2048x1152"] {
            assert!(
                check_size_for_model(Some(ok), crate::config::DEFAULT_MODEL).is_ok(),
                "{ok}"
            );
        }
        for bad in [
            "1000x1000",
            "512x512",
            "4096x1024",
            "3840x1024",
            "3840x3840",
            "x",
            "0x0",
            "10",
            "-16x16",
        ] {
            assert!(
                check_size_for_model(Some(bad), crate::config::DEFAULT_MODEL).is_err(),
                "{bad}"
            );
        }
        assert!(check_size_for_model(Some("512x512"), "other-model").is_ok());
        assert!(check_size_for_model(Some("512x512"), "mine/gpt-image-2").is_err());
    }
}
