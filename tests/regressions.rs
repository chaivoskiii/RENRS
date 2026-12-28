//! Bugs found in the review for the first published version.
use renrs::{Engine, Project};

#[test]
fn show_menu_gallery_se_admite() {
    let src = "screen q:\n    textbutton \"G\" action ShowMenu(\"gallery\")\nlabel start:\n    \"x\"\n";
    Engine::from_source(src).unwrap();
}

#[test]
fn original_starting_with_hash_translates_once() {
    let d = std::env::temp_dir().join(format!("renrs-almohadilla-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let p = Project::create(&d, "x").unwrap();
    std::fs::write(d.join("game/script.rpy"), "label start:\n    \"#1 del ranking\"\n").unwrap();
    p.write_translation_template("en").unwrap();
    let path = d.join("game/tl/en.tsv");
    let first = std::fs::read_to_string(&path).unwrap();
    p.write_translation_template("en").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), first, "no debe duplicar");
    std::fs::write(&path, first.replace("ranking\t", "ranking\t#1 ranked")).unwrap();
    assert_eq!(p.translation("en").get("#1 del ranking").map(String::as_str), Some("#1 ranked"));
    std::fs::remove_dir_all(d).unwrap();
}
