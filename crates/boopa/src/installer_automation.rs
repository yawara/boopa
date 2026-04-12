use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedInstallerAutomationConfig {
    pub ubuntu_autoinstall_enabled: bool,
    pub fedora_kickstart_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallerAutomationConfigResponse {
    pub ubuntu_autoinstall_enabled: bool,
    pub fedora_kickstart_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallerAutomationConfigUpdate {
    pub ubuntu_autoinstall_enabled: bool,
    pub fedora_kickstart_enabled: bool,
}

impl PersistedInstallerAutomationConfig {
    pub fn to_response(&self) -> InstallerAutomationConfigResponse {
        InstallerAutomationConfigResponse {
            ubuntu_autoinstall_enabled: self.ubuntu_autoinstall_enabled,
            fedora_kickstart_enabled: self.fedora_kickstart_enabled,
        }
    }

    pub fn apply_update(&self, update: InstallerAutomationConfigUpdate) -> Self {
        Self {
            ubuntu_autoinstall_enabled: update.ubuntu_autoinstall_enabled,
            fedora_kickstart_enabled: update.fedora_kickstart_enabled,
        }
    }
}
