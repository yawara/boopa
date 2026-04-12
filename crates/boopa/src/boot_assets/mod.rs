use std::{
    fmt,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use boot_recipe::{Architecture, BootMode, DistroId, get_recipe, get_recipe_for};
use image_cache::storage_relative_path;

use crate::autoinstall::{PersistedUbuntuAutoinstallConfig, render_meta_data, render_user_data};
use crate::installer_automation::PersistedInstallerAutomationConfig;

const BINARY_CONTENT_TYPE: &str = "application/octet-stream";
const TEXT_CONTENT_TYPE: &str = "text/plain; charset=utf-8";
const UBUNTU_UEFI_GRUB_CFG_ALIASES: [&str; 4] = [
    "ubuntu/uefi/grub.cfg",
    "ubuntu/uefi/grub/grub.cfg",
    "grub/grub.cfg",
    "boot/grub/grub.cfg",
];
const FEDORA_UEFI_GRUB_CFG_ALIASES: [&str; 6] = [
    "fedora/uefi/grub.cfg",
    "fedora/uefi/grub/grub.cfg",
    "grub/grub.cfg",
    "boot/grub/grub.cfg",
    "grub2/grub.cfg",
    "boot/grub2/grub.cfg",
];
const UBUNTU_UEFI_AUTOINSTALL_USER_DATA_PATH: &str = "ubuntu/uefi/autoinstall/user-data";
const UBUNTU_UEFI_AUTOINSTALL_META_DATA_PATH: &str = "ubuntu/uefi/autoinstall/meta-data";
const FEDORA_UEFI_KICKSTART_PATH: &str = "fedora/uefi/kickstart/ks.cfg";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedBootAsset {
    CachedFile {
        logical_path: String,
        local_path: PathBuf,
        content_type: &'static str,
    },
    Generated {
        logical_path: String,
        bytes: Vec<u8>,
        content_type: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootAssetTransport {
    Http,
    Tftp,
}

#[derive(Debug, Clone)]
pub struct BootAssetResolveRequest<'a> {
    pub distro: DistroId,
    pub uefi_arch: Architecture,
    pub ubuntu_autoinstall: &'a PersistedUbuntuAutoinstallConfig,
    pub installer_automation: PersistedInstallerAutomationConfig,
    pub requested_path: &'a str,
    pub tftp_endpoint: SocketAddr,
    pub guest_http_base_url: &'a str,
    pub transport: BootAssetTransport,
}

impl fmt::Display for BootAssetTransport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Http => "http",
            Self::Tftp => "tftp",
        })
    }
}

impl ResolvedBootAsset {
    pub fn logical_path(&self) -> &str {
        match self {
            Self::CachedFile { logical_path, .. } | Self::Generated { logical_path, .. } => {
                logical_path
            }
        }
    }

    pub fn content_type(&self) -> &'static str {
        match self {
            Self::CachedFile { content_type, .. } | Self::Generated { content_type, .. } => {
                content_type
            }
        }
    }

    pub fn is_generated(&self) -> bool {
        matches!(self, Self::Generated { .. })
    }

    pub async fn read_bytes(&self) -> std::io::Result<Vec<u8>> {
        match self {
            Self::CachedFile { local_path, .. } => tokio::fs::read(local_path).await,
            Self::Generated { bytes, .. } => Ok(bytes.clone()),
        }
    }
}

pub fn resolve_asset(
    cache_root: &Path,
    distro: DistroId,
    requested_path: &str,
    tftp_endpoint: SocketAddr,
    guest_http_base_url: &str,
    transport: BootAssetTransport,
) -> Option<ResolvedBootAsset> {
    resolve_asset_with_installer_settings(
        cache_root,
        BootAssetResolveRequest {
            distro,
            uefi_arch: Architecture::X86_64,
            ubuntu_autoinstall: &PersistedUbuntuAutoinstallConfig::default(),
            installer_automation: PersistedInstallerAutomationConfig::default(),
            requested_path,
            tftp_endpoint,
            guest_http_base_url,
            transport,
        },
    )
}

pub fn resolve_asset_with_installer_settings(
    cache_root: &Path,
    request: BootAssetResolveRequest<'_>,
) -> Option<ResolvedBootAsset> {
    let normalized = request.requested_path.trim_start_matches('/');

    if let Some(asset) = resolve_generated_asset(
        request.distro,
        request.uefi_arch,
        request.ubuntu_autoinstall,
        &request.installer_automation,
        normalized,
        request.tftp_endpoint,
        request.guest_http_base_url,
        request.transport,
    ) {
        return Some(asset);
    }

    [BootMode::Bios, BootMode::Uefi]
        .into_iter()
        .filter_map(|mode| {
            recipe_for(request.distro, mode, request.uefi_arch)
                .ok()
                .map(|recipe| (mode, recipe))
        })
        .flat_map(|(mode, recipe)| {
            let arch = if mode == BootMode::Uefi {
                request.uefi_arch
            } else {
                Architecture::X86_64
            };
            recipe
                .assets
                .into_iter()
                .map(move |asset| (mode, arch, asset))
        })
        .find_map(|(mode, arch, asset)| {
            if asset.relative_path == normalized
                && asset_is_available_over(request.transport, normalized)
            {
                Some(ResolvedBootAsset::CachedFile {
                    logical_path: asset.relative_path,
                    local_path: cache_root.join(storage_relative_path(normalized, mode, arch)),
                    content_type: BINARY_CONTENT_TYPE,
                })
            } else {
                None
            }
        })
}

fn resolve_generated_asset(
    distro: DistroId,
    uefi_arch: Architecture,
    ubuntu_autoinstall: &PersistedUbuntuAutoinstallConfig,
    installer_automation: &PersistedInstallerAutomationConfig,
    normalized: &str,
    tftp_endpoint: SocketAddr,
    guest_http_base_url: &str,
    transport: BootAssetTransport,
) -> Option<ResolvedBootAsset> {
    let generated = match distro {
        DistroId::Ubuntu if UBUNTU_UEFI_GRUB_CFG_ALIASES.contains(&normalized) => Some((
            "ubuntu/uefi/grub.cfg",
            render_ubuntu_uefi_grub_cfg(
                tftp_endpoint,
                guest_http_base_url,
                installer_automation.ubuntu_autoinstall_enabled,
            ),
            true,
        )),
        DistroId::Ubuntu
            if installer_automation.ubuntu_autoinstall_enabled
                && normalized == UBUNTU_UEFI_AUTOINSTALL_USER_DATA_PATH =>
        {
            Some((
                UBUNTU_UEFI_AUTOINSTALL_USER_DATA_PATH,
                render_user_data(ubuntu_autoinstall).ok()?,
                false,
            ))
        }
        DistroId::Ubuntu
            if installer_automation.ubuntu_autoinstall_enabled
                && normalized == UBUNTU_UEFI_AUTOINSTALL_META_DATA_PATH =>
        {
            Some((
                UBUNTU_UEFI_AUTOINSTALL_META_DATA_PATH,
                render_meta_data(ubuntu_autoinstall),
                false,
            ))
        }
        DistroId::Fedora if FEDORA_UEFI_GRUB_CFG_ALIASES.contains(&normalized) => Some((
            "fedora/uefi/grub.cfg",
            render_fedora_uefi_grub_cfg(
                tftp_endpoint,
                guest_http_base_url,
                uefi_arch,
                installer_automation.fedora_kickstart_enabled,
            ),
            true,
        )),
        DistroId::Fedora
            if installer_automation.fedora_kickstart_enabled
                && normalized == FEDORA_UEFI_KICKSTART_PATH =>
        {
            Some((
                FEDORA_UEFI_KICKSTART_PATH,
                render_fedora_uefi_kickstart(),
                false,
            ))
        }
        _ => None,
    }?;

    if !generated.2 && transport == BootAssetTransport::Tftp {
        return None;
    }

    Some(ResolvedBootAsset::Generated {
        logical_path: generated.0.to_string(),
        bytes: generated.1.into_bytes(),
        content_type: TEXT_CONTENT_TYPE,
    })
}

fn asset_is_available_over(transport: BootAssetTransport, path: &str) -> bool {
    !matches!(
        (transport, path),
        (BootAssetTransport::Tftp, "ubuntu/uefi/live-server.iso")
    )
}

fn render_ubuntu_uefi_grub_cfg(
    tftp_endpoint: SocketAddr,
    guest_http_base_url: &str,
    installer_enabled: bool,
) -> String {
    let autoinstall_seed = format!("{guest_http_base_url}/boot/ubuntu/uefi/autoinstall/");
    let installer_args = if installer_enabled {
        format!(" autoinstall 'ds=nocloud-net;s={autoinstall_seed}'")
    } else {
        String::new()
    };
    let title = if installer_enabled {
        "boopa ubuntu uefi autoinstall"
    } else {
        "boopa ubuntu uefi installer"
    };
    let echo = if installer_enabled {
        "Booting Ubuntu UEFI autoinstall through boopa TFTP"
    } else {
        "Booting Ubuntu UEFI installer through boopa TFTP"
    };
    format!(
        "set default=0\nset timeout=2\nset pager=1\n\ninsmod efinet\ninsmod net\ninsmod tftp\nnet_bootp\nset root=(tftp,{tftp_endpoint})\n\nmenuentry \"{title}\" {{\n    echo \"{echo}\"\n    linux /ubuntu/uefi/kernel ip=dhcp boot=casper iso-url={guest_http_base_url}/boot/ubuntu/uefi/live-server.iso{installer_args} console=ttyS0,115200n8 ---\n    initrd /ubuntu/uefi/initrd\n    boot\n}}\n"
    )
}

fn render_fedora_uefi_grub_cfg(
    tftp_endpoint: SocketAddr,
    guest_http_base_url: &str,
    arch: Architecture,
    installer_enabled: bool,
) -> String {
    let kickstart_url = format!("{guest_http_base_url}/boot/{FEDORA_UEFI_KICKSTART_PATH}");
    let installer_args = if installer_enabled {
        format!(" inst.ks={kickstart_url}")
    } else {
        String::new()
    };
    let title = if installer_enabled {
        "boopa fedora uefi kickstart"
    } else {
        "boopa fedora uefi installer"
    };
    let echo = if installer_enabled {
        "Booting Fedora UEFI Kickstart through boopa TFTP"
    } else {
        "Booting Fedora UEFI installer through boopa TFTP"
    };
    let kernel_command = if arch == Architecture::Aarch64 {
        "linux"
    } else {
        "linuxefi"
    };
    let initrd_command = if arch == Architecture::Aarch64 {
        "initrd"
    } else {
        "initrdefi"
    };
    format!(
        "set default=0\nset timeout=2\nset pager=1\n\ninsmod efinet\ninsmod net\ninsmod tftp\nnet_bootp\nset root=(tftp,{tftp_endpoint})\n\nmenuentry \"{title}\" {{\n    echo \"{echo}\"\n    {kernel_command} /fedora/uefi/kernel ip=dhcp{installer_args} console=ttyS0,115200n8\n    {initrd_command} /fedora/uefi/initrd\n    boot\n}}\n"
    )
}

fn recipe_for(
    distro: DistroId,
    mode: BootMode,
    uefi_arch: Architecture,
) -> Result<boot_recipe::RecipeOutput, boot_recipe::RecipeError> {
    match mode {
        BootMode::Bios => get_recipe(distro, mode),
        BootMode::Uefi => get_recipe_for(distro, mode, uefi_arch),
    }
}

fn render_fedora_uefi_kickstart() -> String {
    "url --url=https://download.fedoraproject.org/pub/fedora/linux/releases/42/Server/x86_64/os/\nlang en_US.UTF-8\nkeyboard us\ntimezone UTC --utc\nnetwork --bootproto=dhcp --device=link --activate\nrootpw --lock\ntext\nreboot\nzerombr\nclearpart --all --initlabel\nautopart\n%packages\n@^minimal-environment\n%end\n".to_string()
}

#[cfg(test)]
mod tests {
    use std::{
        net::{IpAddr, Ipv4Addr, SocketAddr},
        path::Path,
    };

    use boot_recipe::{Architecture, DistroId};

    use super::{
        BootAssetResolveRequest, BootAssetTransport, FEDORA_UEFI_KICKSTART_PATH, ResolvedBootAsset,
        UBUNTU_UEFI_AUTOINSTALL_USER_DATA_PATH, resolve_asset,
        resolve_asset_with_installer_settings,
    };
    use crate::autoinstall::{PersistedUbuntuAutoinstallConfig, UbuntuStorageLayout};
    use crate::installer_automation::PersistedInstallerAutomationConfig;

    #[test]
    fn resolves_known_asset_path() {
        let resolved = resolve_asset(
            Path::new("/tmp/cache"),
            DistroId::Ubuntu,
            "ubuntu/bios/kernel",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 6969),
            "http://127.0.0.1:8080",
            BootAssetTransport::Http,
        );
        assert_eq!(
            resolved,
            Some(ResolvedBootAsset::CachedFile {
                logical_path: "ubuntu/bios/kernel".to_string(),
                local_path: Path::new("/tmp/cache/ubuntu/bios/kernel").to_path_buf(),
                content_type: super::BINARY_CONTENT_TYPE,
            })
        );
    }

    #[test]
    fn resolves_generated_ubuntu_uefi_grub_aliases_to_identical_bytes() {
        let endpoint = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 2, 2)), 16969);
        let installer_settings = PersistedInstallerAutomationConfig {
            ubuntu_autoinstall_enabled: true,
            fedora_kickstart_enabled: false,
        };

        let assets = [
            "ubuntu/uefi/grub.cfg",
            "ubuntu/uefi/grub/grub.cfg",
            "grub/grub.cfg",
            "boot/grub/grub.cfg",
        ]
        .into_iter()
        .map(|path| {
            resolve_asset_with_installer_settings(
                Path::new("/tmp/cache"),
                BootAssetResolveRequest {
                    distro: DistroId::Ubuntu,
                    uefi_arch: Architecture::X86_64,
                    ubuntu_autoinstall: &PersistedUbuntuAutoinstallConfig::default(),
                    installer_automation: installer_settings.clone(),
                    requested_path: path,
                    tftp_endpoint: endpoint,
                    guest_http_base_url: "http://10.0.2.2:18080",
                    transport: BootAssetTransport::Tftp,
                },
            )
        })
        .collect::<Option<Vec<_>>>()
        .expect("all aliases resolve");

        assert!(assets.iter().all(ResolvedBootAsset::is_generated));
        let bytes = assets[0].read_bytes();
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let first = runtime.block_on(bytes).expect("bytes");
        for asset in assets.iter().skip(1) {
            assert_eq!(asset.logical_path(), "ubuntu/uefi/grub.cfg");
            assert_eq!(runtime.block_on(asset.read_bytes()).expect("bytes"), first);
        }
        let payload = String::from_utf8(first).expect("utf8");
        assert!(payload.contains("root=(tftp,10.0.2.2:16969)"));
        assert!(payload.contains("boot=casper"));
        assert!(payload.contains("iso-url=http://10.0.2.2:18080/boot/ubuntu/uefi/live-server.iso"));
        assert!(payload.contains("autoinstall"));
        assert!(
            payload
                .contains("ds=nocloud-net;s=http://10.0.2.2:18080/boot/ubuntu/uefi/autoinstall/")
        );
    }

    #[test]
    fn ubuntu_uefi_live_server_iso_is_http_only() {
        let http_resolved = resolve_asset(
            Path::new("/tmp/cache"),
            DistroId::Ubuntu,
            "ubuntu/uefi/live-server.iso",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 2, 2)), 16969),
            "http://10.0.2.2:18080",
            BootAssetTransport::Http,
        );
        assert!(matches!(
            http_resolved,
            Some(ResolvedBootAsset::CachedFile { .. })
        ));

        let tftp_resolved = resolve_asset(
            Path::new("/tmp/cache"),
            DistroId::Ubuntu,
            "ubuntu/uefi/live-server.iso",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 2, 2)), 16969),
            "http://10.0.2.2:18080",
            BootAssetTransport::Tftp,
        );
        assert!(tftp_resolved.is_none());
    }

    #[test]
    fn generated_grub_config_is_unavailable_for_non_matching_distro() {
        let resolved = resolve_asset(
            Path::new("/tmp/cache"),
            DistroId::Fedora,
            "ubuntu/uefi/grub.cfg",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 6969),
            "http://127.0.0.1:8080",
            BootAssetTransport::Http,
        );
        assert!(resolved.is_none());
    }

    #[test]
    fn ubuntu_autoinstall_seed_assets_are_http_only() {
        let user_data = resolve_asset_with_installer_settings(
            Path::new("/tmp/cache"),
            BootAssetResolveRequest {
                distro: DistroId::Ubuntu,
                uefi_arch: Architecture::X86_64,
                ubuntu_autoinstall: &PersistedUbuntuAutoinstallConfig {
                    hostname: "custom-host".to_string(),
                    username: "ubuntu".to_string(),
                    password_hash: PersistedUbuntuAutoinstallConfig::default().password_hash,
                    locale: "ja_JP.UTF-8".to_string(),
                    keyboard_layout: "jp".to_string(),
                    timezone: "Asia/Tokyo".to_string(),
                    storage_layout: UbuntuStorageLayout::Lvm,
                    install_open_ssh: true,
                    allow_password_auth: false,
                    authorized_keys: vec!["ssh-ed25519 AAAA test@example".to_string()],
                    packages: vec!["curl".to_string(), "git".to_string()],
                },
                installer_automation: PersistedInstallerAutomationConfig {
                    ubuntu_autoinstall_enabled: true,
                    fedora_kickstart_enabled: false,
                },
                requested_path: UBUNTU_UEFI_AUTOINSTALL_USER_DATA_PATH,
                tftp_endpoint: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 6969),
                guest_http_base_url: "http://127.0.0.1:8080",
                transport: BootAssetTransport::Http,
            },
        )
        .expect("user-data");
        assert!(user_data.is_generated());
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let payload = String::from_utf8(runtime.block_on(user_data.read_bytes()).expect("bytes"))
            .expect("utf8");
        assert!(payload.contains("#cloud-config"));
        assert!(payload.contains("autoinstall:"));
        assert!(payload.contains("hostname: custom-host"));
        assert!(payload.contains("layout: jp"));
        assert!(payload.contains("name: lvm"));
        assert!(payload.contains("- curl"));

        let tftp_user_data = resolve_asset(
            Path::new("/tmp/cache"),
            DistroId::Ubuntu,
            UBUNTU_UEFI_AUTOINSTALL_USER_DATA_PATH,
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 6969),
            "http://127.0.0.1:8080",
            BootAssetTransport::Tftp,
        );
        assert!(tftp_user_data.is_none());
    }

    #[test]
    fn resolves_generated_fedora_uefi_grub_and_kickstart() {
        let endpoint = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 2, 2)), 16969);
        let installer_settings = PersistedInstallerAutomationConfig {
            ubuntu_autoinstall_enabled: false,
            fedora_kickstart_enabled: true,
        };
        let grub = resolve_asset_with_installer_settings(
            Path::new("/tmp/cache"),
            BootAssetResolveRequest {
                distro: DistroId::Fedora,
                uefi_arch: Architecture::X86_64,
                ubuntu_autoinstall: &PersistedUbuntuAutoinstallConfig::default(),
                installer_automation: installer_settings.clone(),
                requested_path: "grub/grub.cfg",
                tftp_endpoint: endpoint,
                guest_http_base_url: "http://10.0.2.2:18080",
                transport: BootAssetTransport::Tftp,
            },
        )
        .expect("grub");
        assert!(grub.is_generated());
        assert_eq!(grub.logical_path(), "fedora/uefi/grub.cfg");
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let grub_payload =
            String::from_utf8(runtime.block_on(grub.read_bytes()).expect("bytes")).expect("utf8");
        assert!(grub_payload.contains("linuxefi /fedora/uefi/kernel"));
        assert!(grub_payload.contains("initrdefi /fedora/uefi/initrd"));
        assert!(
            grub_payload
                .contains("inst.ks=http://10.0.2.2:18080/boot/fedora/uefi/kickstart/ks.cfg")
        );

        let kickstart = resolve_asset_with_installer_settings(
            Path::new("/tmp/cache"),
            BootAssetResolveRequest {
                distro: DistroId::Fedora,
                uefi_arch: Architecture::X86_64,
                ubuntu_autoinstall: &PersistedUbuntuAutoinstallConfig::default(),
                installer_automation: installer_settings,
                requested_path: FEDORA_UEFI_KICKSTART_PATH,
                tftp_endpoint: endpoint,
                guest_http_base_url: "http://10.0.2.2:18080",
                transport: BootAssetTransport::Http,
            },
        )
        .expect("ks");
        let kickstart_payload =
            String::from_utf8(runtime.block_on(kickstart.read_bytes()).expect("bytes"))
                .expect("utf8");
        assert!(kickstart_payload.contains("url --url=https://download.fedoraproject.org/pub/fedora/linux/releases/42/Server/x86_64/os/"));
        assert!(kickstart_payload.contains("lang en_US.UTF-8"));
        assert!(kickstart_payload.contains("%packages"));
    }

    #[test]
    fn fedora_uefi_aarch64_grub_uses_generic_linux_commands() {
        let endpoint = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 2, 2)), 16969);
        let installer_settings = PersistedInstallerAutomationConfig {
            ubuntu_autoinstall_enabled: false,
            fedora_kickstart_enabled: false,
        };
        let grub = resolve_asset_with_installer_settings(
            Path::new("/tmp/cache"),
            BootAssetResolveRequest {
                distro: DistroId::Fedora,
                uefi_arch: Architecture::Aarch64,
                ubuntu_autoinstall: &PersistedUbuntuAutoinstallConfig::default(),
                installer_automation: installer_settings,
                requested_path: "fedora/uefi/grub.cfg",
                tftp_endpoint: endpoint,
                guest_http_base_url: "http://10.0.2.2:18080",
                transport: BootAssetTransport::Tftp,
            },
        )
        .expect("grub");
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let grub_payload =
            String::from_utf8(runtime.block_on(grub.read_bytes()).expect("bytes")).expect("utf8");
        assert!(grub_payload.contains("linux /fedora/uefi/kernel"));
        assert!(grub_payload.contains("initrd /fedora/uefi/initrd"));
        assert!(!grub_payload.contains("linuxefi"));
        assert!(!grub_payload.contains("initrdefi"));
    }
}
