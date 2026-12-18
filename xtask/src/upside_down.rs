// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

// ˙ʎɐʍ sᴉɥʇ ʇᴉ ʇɟǝꞁ I ʎɥʍ ʞsɐ ʇ'uoᗡ
// ˙pɐǝɥ ɹnoʎ uɹnʇ ʇsnɾ 'sᴉɥʇ pɐǝɹ uɐɔ noʎ ɟI
const UPSIDE_DOWN_MAP: &[(char, char)] = &[
    // Lowercase (o, s, x, z unchanged)
    ('a', 'ɐ'),
    ('b', 'q'),
    ('c', 'ɔ'),
    ('d', 'p'),
    ('e', 'ǝ'),
    ('f', 'ɟ'),
    ('g', 'ᵷ'),
    ('h', 'ɥ'),
    ('i', 'ᴉ'),
    ('j', 'ɾ'),
    ('k', 'ʞ'),
    ('l', 'ꞁ'),
    ('m', 'ɯ'),
    ('n', 'u'),
    ('p', 'd'),
    ('q', 'b'),
    ('r', 'ɹ'),
    ('t', 'ʇ'),
    ('u', 'n'),
    ('v', 'ʌ'),
    ('w', 'ʍ'),
    ('y', 'ʎ'),
    // Uppercase (H, I, N, O, S, X, Z unchanged)
    ('A', 'Ɐ'),
    ('B', 'ᗺ'),
    ('C', 'Ɔ'),
    ('D', 'ᗡ'),
    ('E', 'Ǝ'),
    ('F', 'Ⅎ'),
    ('G', '⅁'),
    ('J', 'ſ'),
    ('K', 'ʞ'),
    ('L', 'Ꞁ'),
    ('M', 'W'),
    ('P', 'Ԁ'),
    ('Q', 'Ὁ'),
    ('R', 'ᴚ'),
    ('T', '⟘'),
    ('U', '∩'),
    ('V', 'Λ'),
    ('W', 'M'),
    ('Y', 'ʎ'),
    // Digits (0, 8 unchanged)
    ('1', 'Ɩ'),
    ('2', 'ᘔ'),
    ('3', 'Ɛ'),
    ('4', 'ㄣ'),
    ('5', 'ϛ'),
    ('6', '9'),
    ('7', 'ㄥ'),
    ('9', '6'),
    // Punctuation & symbols
    ('_', '‾'),
    (',', '\''),
    (';', '⸵'),
    ('.', '˙'),
    ('?', '¿'),
    ('!', '¡'),
    ('\'', ','),
    ('"', '„'),
    ('`', ','),
    ('(', ')'),
    (')', '('),
    ('[', ']'),
    (']', '['),
    ('<', '>'),
    ('>', '<'),
    ('&', '⅋'),
    ('^', '⌄'),
    ('…', '⋯'),
];

pub fn to_upside_down(input: &str) -> String {
    let mut segments = Vec::new();
    let mut chars = input.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch == '{' {
            // Keep Fluent placeholders such as `{ $name }` intact.
            let mut placeholder = String::new();
            for c in chars.by_ref() {
                placeholder.push(c);
                if c == '}' {
                    break;
                }
            }
            segments.push(placeholder);
        } else {
            let mut plain = Vec::new();
            while let Some(&c) = chars.peek() {
                if c == '{' {
                    break;
                }
                chars.next();

                let mapped = UPSIDE_DOWN_MAP
                    .iter()
                    .find(|&&(src, _)| src == c)
                    .map_or(c, |&(_, dst)| dst);

                plain.push(mapped);
            }

            segments.push(plain.into_iter().rev().collect());
        }
    }

    segments.into_iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_to_upside_down_basic_text_and_symbols() {
        assert_eq!(to_upside_down(""), "");
        assert_eq!(to_upside_down("abc"), "ɔqɐ");
        assert_eq!(to_upside_down("osxz"), "zxso");
        assert_eq!(to_upside_down("HINOSXZ"), "ZXSONIH");
        assert_eq!(to_upside_down("0123456789"), "68ㄥ9ϛㄣƐᘔƖ0");
        assert_eq!(to_upside_down("(a)[b]<c>"), "<ɔ>[q](ɐ)");
        assert_eq!(to_upside_down("Hello, world?!"), "¡¿pꞁɹoʍ 'oꞁꞁǝH");
        assert_eq!(to_upside_down("Services & Mirrors…"), "⋯sɹoɹɹᴉW ⅋ sǝɔᴉʌɹǝS");
        assert_eq!(to_upside_down("a_b'\"`^;."), "˙⸵⌄,„,q‾ɐ");
    }

    #[test]
    fn test_to_upside_down_preserves_fluent_placeholders() {
        assert_eq!(to_upside_down("Hello { $name }!"), "¡{ $name } oꞁꞁǝH");
        assert_eq!(
            to_upside_down("Deleted { $succeeded } mods, { $failed } failed"),
            "pǝꞁᴉɐɟ { $failed } 'spoɯ { $succeeded } pǝʇǝꞁǝᗡ"
        );
        assert_eq!(to_upside_down("{ $a }{ $b }"), "{ $b }{ $a }");
        assert_eq!(to_upside_down("{ $name } · Ready"), "ʎpɐǝᴚ · { $name }");
    }

    #[test]
    fn test_to_upside_down_known_ui_strings() {
        assert_eq!(to_upside_down("Craft Port"), "ʇɹoԀ ʇɟɐɹƆ");
        assert_eq!(
            to_upside_down("English (Upside Down)"),
            "(uʍoᗡ ǝpᴉsd∩) ɥsᴉꞁᵷuƎ"
        );
        assert_eq!(to_upside_down("Home"), "ǝɯoH");
        assert_eq!(
            to_upside_down("Minecraft 1.17 – 1.20.4"),
            "ㄣ˙0ᘔ˙Ɩ – ㄥƖ˙Ɩ ʇɟɐɹɔǝuᴉW"
        );
    }
}
