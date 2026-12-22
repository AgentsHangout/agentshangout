//! WR1, WR5 to WR9: the story and its cards, run from tests/wrapped_ui.cjs.
#[test]
fn wrapped_ui() {
    let output =
        std::process::Command::new("node").arg("tests/wrapped_ui.cjs").output().expect("node runs");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
