//! Cartridge rendering shared by in-memory and file-based build frontends.

use std::fs;
use std::io;

use pax_manifest::{cartridge_generation::CommonProperty, PaxManifest};

use std::path::{Path, PathBuf};

pub mod templating;

pub const CARTRIDGE_PARTIAL_PATH: &str = "cartridge.partial.rs";

/// Write the generated cartridge to the caller's prepared output directory.
/// The CLI includes this file from `runnable!` or the legacy `#[main]` shorthand.
pub fn generate_cartridge_partial_rs(
    pax_dir: &PathBuf,
    merged_manifest: &PaxManifest,
    userland_manifest: &PaxManifest,
    is_designtime: bool,
) -> PathBuf {
    let generated = render_cartridge(merged_manifest, userland_manifest, is_designtime);
    let path = pax_dir.join(CARTRIDGE_PARTIAL_PATH);
    write_if_changed(&path, generated.as_bytes()).unwrap();
    path
}

/// Render the program without writing files or invoking another toolchain.
pub fn render_cartridge(
    merged_manifest: &PaxManifest,
    userland_manifest: &PaxManifest,
    is_designtime: bool,
) -> String {
    render_program(merged_manifest, userland_manifest, is_designtime, None)
}

#[doc(hidden)]
pub fn render_program(
    merged_manifest: &PaxManifest,
    userland_manifest: &PaxManifest,
    is_designtime: bool,
    plan: Option<&crate::split::SplitPlan>,
) -> String {
    let components = merged_manifest.generate_codegen_component_info();
    let mut entry;
    let (delivery, entry) = if let Some(plan) = plan.filter(|p| !p.sites.is_empty()) {
        assert!(!is_designtime);
        entry = userland_manifest.clone();
        (Some(plan.partition(&mut entry, &components)), &entry)
    } else {
        (None, userland_manifest)
    };
    templating::press_template_codegen_cartridge_snippet(
        templating::TemplateArgsCodegenCartridgeSnippet {
            cartridge_struct_id: merged_manifest.get_main_cartridge_struct_id(),
            definition_to_instance_traverser_struct_id: userland_manifest
                .get_main_definition_to_instance_traverser_struct_id(),
            components,
            delivery,
            common_properties: CommonProperty::get_as_common_property(),
            type_table: userland_manifest.type_table.clone(),
            is_designtime,
            requires_3d: userland_manifest.requires_3d(),
            manifest_literal: if is_designtime {
                let json =
                    serde_json::to_string(userland_manifest).expect("serialize editable manifest");
                proc_macro2::Literal::string(&json).to_string()
            } else {
                // A single literal works in memory and in file-based builds.
                // App and loader expansions never share a sidecar or a symbol.
                let bytes =
                    pax_manifest::binary::to_release_vec(entry).expect("encode release manifest");
                proc_macro2::Literal::byte_string(&bytes).to_string()
            },
            engine_import_path: userland_manifest.engine_import_path.clone(),
        },
    )
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Ok(existing) = fs::read(path) {
        if existing == bytes {
            return Ok(());
        }
    }

    fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn write_if_changed_preserves_mtime_when_contents_match() {
        let dir = tempfile::tempdir().expect("tempdir should be created");
        let path = dir.path().join("cartridge.partial.rs");
        fs::write(&path, b"same").expect("initial write should succeed");
        let old_mtime = SystemTime::now() - Duration::from_secs(60);
        filetime::set_file_mtime(&path, filetime::FileTime::from_system_time(old_mtime))
            .expect("mtime should be settable");
        let expected_mtime = fs::metadata(&path)
            .expect("metadata should be readable")
            .modified()
            .expect("mtime should be readable");

        write_if_changed(&path, b"same").expect("matching write should succeed");

        let actual_mtime = fs::metadata(&path)
            .expect("metadata should be readable")
            .modified()
            .expect("mtime should be readable");
        assert_eq!(actual_mtime, expected_mtime);
    }

    #[test]
    fn write_if_changed_updates_contents_when_they_differ() {
        let dir = tempfile::tempdir().expect("tempdir should be created");
        let path = dir.path().join("cartridge.partial.rs");
        fs::write(&path, b"old").expect("initial write should succeed");

        write_if_changed(&path, b"new").expect("changed write should succeed");

        assert_eq!(fs::read(&path).expect("file should be readable"), b"new");
    }
}
