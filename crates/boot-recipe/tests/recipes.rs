use boot_recipe::{Architecture, BootMode, DistroId, all_distros, get_recipe, get_recipe_for};

#[test]
fn exposes_all_supported_distros() {
    assert_eq!(
        all_distros(),
        vec![DistroId::Ubuntu, DistroId::Fedora, DistroId::Arch]
    );
}

#[test]
fn builds_non_empty_recipes_for_every_mode() {
    for distro in all_distros() {
        for mode in [BootMode::Bios, BootMode::Uefi] {
            let recipe = get_recipe(distro, mode).expect("recipe");
            assert!(!recipe.assets.is_empty());
            assert!(!recipe.dhcp.boot_filename.is_empty());
            assert_eq!(recipe.distro, distro);
            assert_eq!(recipe.boot_mode, mode);
        }
    }
}

#[test]
fn ubuntu_uefi_recipe_includes_live_server_iso_asset() {
    let recipe = get_recipe(DistroId::Ubuntu, BootMode::Uefi).expect("recipe");
    let iso_asset = recipe
        .assets
        .into_iter()
        .find(|asset| asset.relative_path == "ubuntu/uefi/live-server.iso")
        .expect("ubuntu uefi iso asset");

    assert_eq!(iso_asset.logical_name, "iso");
    assert_eq!(
        iso_asset.source_url,
        "https://releases.ubuntu.com/24.04/ubuntu-24.04.4-live-server-amd64.iso"
    );
}

#[test]
fn ubuntu_and_fedora_uefi_expose_aarch64_recipes() {
    let ubuntu = get_recipe_for(DistroId::Ubuntu, BootMode::Uefi, Architecture::Aarch64)
        .expect("ubuntu aarch64 recipe");
    assert_eq!(ubuntu.arch, Architecture::Aarch64);
    assert!(
        ubuntu
            .assets
            .iter()
            .any(|asset| asset.relative_path == "ubuntu/uefi/grubaa64.efi")
    );

    let fedora = get_recipe_for(DistroId::Fedora, BootMode::Uefi, Architecture::Aarch64)
        .expect("fedora aarch64 recipe");
    assert_eq!(fedora.arch, Architecture::Aarch64);
    assert!(
        fedora
            .assets
            .iter()
            .any(|asset| asset.relative_path == "fedora/uefi/bootaa64.efi")
    );
}

#[test]
fn arch_uefi_recipe_uses_official_netboot_ipxe_asset() {
    let arch = get_recipe(DistroId::Arch, BootMode::Uefi).expect("arch uefi recipe");
    let efi_asset = arch
        .assets
        .iter()
        .find(|asset| asset.relative_path == "arch/uefi/ipxe-arch.efi")
        .expect("arch uefi efi asset");
    assert_eq!(arch.dhcp.boot_filename, "arch/uefi/ipxe-arch.efi");
    assert_eq!(
        efi_asset.source_url,
        "https://archlinux.org/static/netboot/ipxe-arch.efi"
    );
}
