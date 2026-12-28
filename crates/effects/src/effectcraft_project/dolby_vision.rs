//! Local mirror of `craft_media::dolby_vision` metadata summary for EffectCraft's embedded
//! `effectcraft_project::Footage::dolby_vision` field, avoiding a duplicate `craft-media` git rev
//! in `Cargo.lock`.

use serde::{Deserialize, Serialize};

/// Base layer compatibility of a Dolby Vision stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseLayer {
    /// BT.2100 HLG base layer (e.g. profile 8.4).
    Hlg,
    /// BT.2100 PQ base layer (e.g. profile 8.1).
    Pq,
    /// Standard dynamic range base layer (e.g. profile 8.2).
    Sdr,
    /// Proprietary/untagged base layer (e.g. profile 5).
    None,
    /// Unknown cross-compatibility ID.
    Unknown(u8),
}

impl BaseLayer {
    pub fn name(self) -> &'static str {
        match self {
            BaseLayer::Hlg => "HLG base layer",
            BaseLayer::Pq => "PQ base layer",
            BaseLayer::Sdr => "SDR base layer",
            BaseLayer::None => "no base layer",
            BaseLayer::Unknown(_) => "unknown base layer",
        }
    }
}

/// Summary of a Dolby Vision decoder configuration record (`dvcC`/`dvvC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DolbyVisionSummary {
    pub major: u8,
    pub minor: u8,
    pub profile: u8,
    pub level: u8,
    pub compat_id: u8,
}

impl DolbyVisionSummary {
    /// Parse the first 5 bytes of a `dvcC`/`dvvC` configuration record.
    pub fn from_record(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 5 {
            return None;
        }
        Some(Self { major: bytes[0], minor: bytes[1], profile: bytes[2] >> 1, level: ((bytes[2] & 1) << 5) | (bytes[3] >> 3), compat_id: bytes[4] >> 4 })
    }

    pub fn base_layer(self) -> BaseLayer {
        match self.compat_id {
            1 => BaseLayer::Pq,
            2 => BaseLayer::Sdr,
            4 => BaseLayer::Hlg,
            0 => BaseLayer::None,
            other => BaseLayer::Unknown(other),
        }
    }

    pub fn label(self, translate: impl FnOnce(&'static str) -> String) -> String {
        format!("{}.{} ({})", self.profile, self.compat_id, translate(self.base_layer().name()))
    }
}

/// "Dolby Vision 8.4 (HLG base layer)": [`DolbyVisionSummary::label`] prefixed by the format name.
pub fn captioned(dv: &DolbyVisionSummary, translate: impl FnOnce(&'static str) -> String) -> String {
    format!("Dolby Vision {}", dv.label(translate))
}
