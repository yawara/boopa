use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DistroId {
    Ubuntu,
    Fedora,
    Arch,
}

impl DistroId {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ubuntu => "Ubuntu",
            Self::Fedora => "Fedora",
            Self::Arch => "Arch Linux",
        }
    }
}

impl std::fmt::Display for DistroId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Ubuntu => "Ubuntu",
            Self::Fedora => "Fedora",
            Self::Arch => "Arch Linux",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BootMode {
    Bios,
    Uefi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Architecture {
    #[serde(rename = "x86_64")]
    X86_64,
    #[serde(rename = "aarch64")]
    Aarch64,
}

impl Architecture {
    pub fn label(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
        }
    }
}

impl std::fmt::Display for Architecture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DhcpOptionHint {
    pub key: String,
    pub value: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DhcpGuidance {
    pub boot_filename: String,
    pub next_server: String,
    pub architecture: String,
    pub notes: Vec<String>,
    pub options: Vec<DhcpOptionHint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootAsset {
    pub logical_name: String,
    pub relative_path: String,
    pub source_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeOutput {
    pub distro: DistroId,
    pub boot_mode: BootMode,
    pub arch: Architecture,
    pub label: String,
    pub assets: Vec<BootAsset>,
    pub dhcp: DhcpGuidance,
}

pub fn all_distros() -> Vec<DistroId> {
    vec![DistroId::Ubuntu, DistroId::Fedora, DistroId::Arch]
}

pub fn all_architectures() -> Vec<Architecture> {
    vec![Architecture::X86_64, Architecture::Aarch64]
}

pub fn get_recipe(distro: DistroId, mode: BootMode) -> Result<RecipeOutput, RecipeError> {
    get_recipe_for(distro, mode, Architecture::X86_64)
}

pub fn get_recipe_for(
    distro: DistroId,
    mode: BootMode,
    arch: Architecture,
) -> Result<RecipeOutput, RecipeError> {
    recipes()
        .iter()
        .find(|recipe| recipe.distro == distro && recipe.boot_mode == mode && recipe.arch == arch)
        .cloned()
        .ok_or(RecipeError::Unsupported)
}

pub fn supported_recipe(distro: DistroId, mode: BootMode, arch: Architecture) -> bool {
    recipes()
        .iter()
        .any(|recipe| recipe.distro == distro && recipe.boot_mode == mode && recipe.arch == arch)
}

pub const RECIPE_MANIFEST_PATH: &str = "crates/boot-recipe/data/recipes.json";

fn recipes() -> &'static [RecipeOutput] {
    static RECIPES: OnceLock<Vec<RecipeOutput>> = OnceLock::new();
    RECIPES.get_or_init(|| {
        serde_json::from_str(include_str!("../data/recipes.json"))
            .expect("boot recipe manifest must be valid JSON")
    })
}

#[derive(Debug, Error)]
pub enum RecipeError {
    #[error("unsupported recipe")]
    Unsupported,
}
