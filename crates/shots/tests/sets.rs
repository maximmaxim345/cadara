mod common;

use common::{filled, scratch, with_pixel};
use shots::{compare_sets, Outcome, Shot, Verdict};
use std::path::{Path, PathBuf};

const GREY: [u8; 4] = [128, 128, 128, 255];

/// Empty folders `tip`, `a` and `b` in a scratch folder for `name`.
fn sets(name: &str) -> [PathBuf; 3] {
    let dir = scratch(name);
    ["tip", "a", "b"].map(|set| {
        let path = dir.join(set);
        std::fs::create_dir_all(&path).expect("the scratch folder is writable");
        path
    })
}

fn write(folder: &Path, name: &str, shot: &Shot) {
    shot.write_png(&folder.join(name)).expect("writable");
}

#[test]
fn a_tip_shot_matching_either_base_run_matches() {
    let dir = scratch("sets");
    let [tip, a, b] = ["tip", "a", "b"].map(|name| {
        let path = dir.join(name);
        std::fs::create_dir_all(&path).expect("the scratch folder is writable");
        path
    });
    let plain = filled(4, 3, GREY);
    let edge = with_pixel(plain.clone(), 2, 1, [130, 128, 128, 255]);
    let write = |folder: &std::path::Path, name: &str, shot: &shots::Shot| {
        shot.write_png(&folder.join(name)).expect("writable");
    };
    write(&a, "noise.png", &plain);
    write(&b, "noise.png", &edge);
    write(&tip, "noise.png", &edge);
    write(&a, "change.png", &plain);
    write(&b, "change.png", &plain);
    write(
        &tip,
        "change.png",
        &with_pixel(plain.clone(), 0, 0, [0, 0, 0, 255]),
    );
    write(&a, "gone.png", &plain);
    write(&b, "gone.png", &plain);
    let out = dir.join("diff");
    let report = compare_sets(&tip, &[a, b], &out, 0).expect("readable folders");

    let row = |name: &str| report.rows.iter().find(|r| r.name == name).expect("listed");
    let noise = row("noise");
    assert_eq!(noise.verdict, Verdict::Matches);
    assert_eq!(
        noise.against[1],
        Outcome::Compared {
            differing: 0,
            largest: 0
        }
    );
    assert_eq!(
        noise.bases,
        Some(Outcome::Compared {
            differing: 1,
            largest: 2
        })
    );
    assert_eq!(row("change").verdict, Verdict::Differs);
    assert_eq!(row("gone").verdict, Verdict::Unchecked);
    assert_eq!(row("gone").against, [Outcome::Missing, Outcome::Missing]);
    assert_eq!(report.exit_code(), 2);
    assert!(out.join("change.vs-a.png").exists());
    assert!(out.join("noise.vs-a.png").exists());
    assert!(
        !out.join("noise.vs-b.png").exists(),
        "no image of equal shots"
    );

    let text = report.to_string();
    assert!(text.contains("change  4x3 @?  ?         1 px, max 128  1 px, max 128  0 px, max 0  differs from both"), "{text}");
    assert!(
        text.contains("3 shots: 1 match, 1 differ, 1 unchecked"),
        "{text}"
    );
}

#[test]
fn a_set_with_a_changed_shot_exits_with_1() {
    let [tip, a, b] = sets("changed");
    let plain = filled(4, 3, GREY);
    for folder in [&a, &b] {
        write(folder, "same.png", &plain);
        write(folder, "change.png", &plain);
    }
    write(&tip, "same.png", &plain);
    write(
        &tip,
        "change.png",
        &with_pixel(plain.clone(), 1, 1, [0, 0, 0, 255]),
    );
    let report = compare_sets(&tip, &[a, b], &tip.join("diff"), 0).expect("readable folders");
    assert_eq!(report.exit_code(), 1);
    assert!(report
        .to_string()
        .contains("2 shots: 1 match, 1 differ, 0 unchecked"));
}

#[test]
fn a_match_within_the_tolerance_is_not_called_a_match() {
    let [tip, a, b] = sets("within");
    let plain = filled(4, 3, GREY);
    let tinted = filled(4, 3, [130, 128, 128, 255]);
    write(&a, "tint.png", &plain);
    write(&b, "tint.png", &plain);
    write(&tip, "tint.png", &tinted);
    let report = compare_sets(&tip, &[a, b], &tip.join("diff"), 2).expect("readable folders");
    assert_eq!(report.rows[0].verdict, Verdict::MatchesWithin);
    assert_eq!(report.exit_code(), 0);
    let text = report.to_string();
    assert!(text.contains("within tolerance 2 of a base run"), "{text}");
    assert!(!text.contains("matches a base run"), "{text}");
    assert!(
        text.contains("1 shots: 0 match, 1 within tolerance 2, 0 differ, 0 unchecked"),
        "{text}"
    );
}

#[test]
fn a_shot_taken_while_the_view_refined_gets_a_note() {
    let [tip, a, _] = sets("refining");
    let mut shot = filled(4, 3, GREY);
    shot.info.renderer = Some("ray tracer (Metal)".into());
    write(&a, "ray.png", &shot);
    shot.info.refining = Some(true);
    write(&tip, "ray.png", &shot);
    let report = compare_sets(&tip, &[a], &tip.join("diff"), 0).expect("readable folders");
    assert_eq!(
        report.rows[0].notes,
        ["A ray traced shot was taken while the view still refined."]
    );
}

#[test]
fn a_png_is_compared_in_place_of_a_raw_shot_of_its_name() {
    let [tip, a, _] = sets("prefer");
    let plain = filled(4, 3, GREY);
    let other = with_pixel(plain.clone(), 0, 0, [0, 0, 0, 255]);
    let mut raw = Vec::new();
    raw.extend_from_slice(&4u32.to_le_bytes());
    raw.extend_from_slice(&3u32.to_le_bytes());
    raw.extend_from_slice(&other.rgba);
    std::fs::write(a.join("both.raw"), &raw).expect("writable");
    write(&a, "both.PNG", &plain);
    write(&tip, "both.png", &plain);
    let report = compare_sets(&tip, &[a], &tip.join("diff"), 0).expect("readable folders");
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].verdict, Verdict::Matches);
}

#[test]
fn a_comparison_clears_the_difference_images_of_the_one_before() {
    let [tip, a, _] = sets("stale");
    let plain = filled(4, 3, GREY);
    let changed = with_pixel(plain.clone(), 0, 0, [0, 0, 0, 255]);
    write(&a, "shot.png", &plain);
    write(&tip, "shot.png", &changed);
    let out = tip.join("diff");
    compare_sets(&tip, std::slice::from_ref(&a), &out, 0).expect("readable folders");
    assert!(out.join("shot.vs-a.png").exists());
    std::fs::write(out.join("notes.txt"), "kept").expect("writable");
    write(&out, "kept.png", &plain);
    write(&tip, "shot.png", &plain);
    let report = compare_sets(&tip, &[a], &out, 0).expect("readable folders");
    assert_eq!(report.rows[0].verdict, Verdict::Matches);
    assert!(!out.join("shot.vs-a.png").exists(), "the old image is gone");
    assert!(out.join("notes.txt").exists() && out.join("kept.png").exists());
}
