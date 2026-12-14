use super::TextIndex;

#[test]
fn supplied_relative_utf16_owners_project_to_actual_native_cache_owners() {
    for (text, range, owners) in [
        ("ABCfiZQ", [3, 6], &[(0, 3), (2, 5)][..]),
        ("😀A😀ZQ", [3, 6], &[(0, 3), (2, 5)][..]),
        ("😀\nAáZQ", [4, 7], &[(0, 4), (0, 4), (2, 6)][..]),
        ("😀\nABffiZQ", [5, 9], &[(0, 5), (3, 8)][..]),
        ("😀\nAאַבQ", [4, 7], &[(2, 6), (0, 4), (0, 4)][..]),
        ("A😀ABZQ", [3, 6], &[(0, 3), (2, 5), (2, 5)][..]),
        ("😀\nAABZQ", [4, 7], &[(1, 5), (2, 6)][..]),
        ("😀\nAABZQ", [4, 7], &[(0, 4), (1, 5)][..]),
        ("😀\nA ZQ", [4, 6], &[(0, 4), (1, 5)][..]),
    ] {
        let document = TextIndex::new(text);
        let characters =
            document.utf16_to_char(range[0]).unwrap()..document.utf16_to_char(range[1]).unwrap();
        let requested = document.source(characters.clone()).unwrap();
        let local = TextIndex::new(document.slice(characters).unwrap());
        for &(relative_offset, absolute_offset) in owners {
            let character =
                requested.characters().start + local.utf16_to_char(relative_offset).unwrap();
            let owner = document.source(character..character + 1).unwrap();
            assert_eq!(owner.utf16().start, absolute_offset);
            assert_eq!(
                owner.relative_to(&requested).unwrap().utf16().start,
                relative_offset
            );
        }
    }
}
