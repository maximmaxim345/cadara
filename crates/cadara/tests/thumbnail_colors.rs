//! A material edited in one tab redraws the thumbnails of the other documents showing it
//! (`docs/specs/materials.md` acceptance item 6).
//!
//! In a file of its own, since a shell points the whole process at its projects folder.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// Opens the document `name` of the example project.
fn open(shell: &mut ShellHarness, name: &str) {
    shell.msg("home");
    shell.msg("openproject:0");
    let shown = (0..12).any(|n| {
        shell.msg(&format!("opendoc:{n}"));
        shell.shown_document().as_deref() == Some(name)
    });
    assert!(shown, "the example project has a document {name}");
}

/// How many pixels of the thumbnail of `name` are clearly red.
fn red(shell: &ShellHarness, name: &str) -> usize {
    let pixels = shell.thumbnail(name).expect("the document has a thumbnail");
    let (pixels, _) = pixels.as_chunks::<4>();
    pixels
        .iter()
        .filter(|p| p[3] == 255 && p[0] / 2 > p[2])
        .count()
}

#[test]
fn a_material_edited_in_one_part_redraws_every_other_document_showing_it() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    open(&mut shell, "Boom");
    shell.material("assign:0:PLA");
    open(&mut shell, "Bushing");
    shell.material("assign:0:PLA");
    shell.render_thumbnails();
    assert_eq!(red(&shell, "Boom"), 0);

    shell.material("edit:PLA:density:1000");
    assert!(
        shell.render_thumbnails().is_empty(),
        "no body looks another"
    );

    shell.material("edit:PLA:color:1,0,0");
    let redrawn = shell.render_thumbnails();
    for (name, stale) in [("Boom", true), ("Desk lamp", true), ("Pedestal", false)] {
        assert_eq!(redrawn.contains(name), stale, "{name} of {redrawn:?}");
        assert_eq!(red(&shell, name) > 0, stale, "{name} shows red");
    }

    shell.material("delete:PLA");
    assert!(shell.render_thumbnails().contains("Boom"));
    assert_eq!(red(&shell, "Boom"), 0);
    shell.msg("undo");
    assert!(shell.render_thumbnails().contains("Boom"));
    assert!(red(&shell, "Boom") > 0, "Undo brings the material back");
}
