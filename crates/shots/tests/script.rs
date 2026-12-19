use shots::script::{outputs, Script};
use std::path::{Path, PathBuf};

#[test]
fn blank_lines_split_command_files_and_out_is_filled_in() {
    let script = Script::parse(
        "# a plate\nmsg newdoc\n  wait  \n\n\n# shoot it\nshot {out}/plate.png\ntiming stop {out}/t.txt\n",
        Path::new("/tmp/run"),
    );
    assert_eq!(
        script.blocks,
        [
            vec!["msg newdoc".to_string(), "wait".into()],
            vec![
                "shot /tmp/run/plate.png".into(),
                "timing stop /tmp/run/t.txt".into()
            ],
        ]
    );
    assert_eq!(
        outputs(&script.blocks[1]),
        [
            PathBuf::from("/tmp/run/plate.png"),
            PathBuf::from("/tmp/run/t.txt")
        ]
    );
    assert!(outputs(&script.blocks[0]).is_empty());
}
