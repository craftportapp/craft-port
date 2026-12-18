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
