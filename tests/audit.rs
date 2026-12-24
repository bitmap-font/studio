//! What each variant promises, over all 11,172 syllables of the shipped project.

use std::path::Path;

use bitkodi::audit::audit;
use bitkodi::check::check_dir;

#[test]
fn no_two_parts_of_a_syllable_are_closer_than_the_smallest_gap() {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    for font in &fonts {
        let close = audit(font).too_close;
        assert!(
            close.is_empty(),
            "variant {}: {} syllables, e.g. {:?}",
            font.variant.id,
            close.len(),
            &close[..close.len().min(10)]
        );
    }
}
