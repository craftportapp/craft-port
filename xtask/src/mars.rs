// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::i18n::FTL_HEADER;
use fluent_syntax::{
    ast::{Entry, PatternElement, Resource},
    serializer,
};

const ULTIMATE_ANSWER: u64 = 42;

// D0n'7 45k why 7h15 3x1575.
// 1f y0u c4n r34d 7h15, c0n6r475, y0u'r3 f20m M425.
pub fn build_martian_ftl(zh_cn_ftl: &str) -> anyhow::Result<String> {
    let converter = marspeak::Builder::new()
        .seed(ULTIMATE_ANSWER)
        .intensity(1.0)
        .build()
        .map_err(|e| anyhow::anyhow!("Failed to initialize marspeak: {e}"))?;
    let zh_res = fluent_syntax::parser::parse(zh_cn_ftl.to_owned())
        .map_err(|(_, errs)| anyhow::anyhow!("Fluent syntax error in zh-CN: {errs:?}"))?;

    let mut body = Vec::new();
    for entry in zh_res.body {
        if let Entry::Message(mut msg) = entry {
            msg.comment = None;
            if let Some(pattern) = &mut msg.value {
                for element in &mut pattern.elements {
                    if let PatternElement::TextElement { value } = element {
                        *value = converter.encode(value);
                    }
                }
            }
            body.push(Entry::Message(msg));
        }
    }

    let martian = Resource { body };
    Ok(format!("{FTL_HEADER}{}", serializer::serialize(&martian)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_martian_ftl_header_encoding_and_determinism() {
        let input = "\
# SPDX-FileCopyrightText: 2026 The Craft Port Authors
# SPDX-License-Identifier: GPL-3.0-or-later

# Source: Craft Port
app-title = Craft Port
# Source: Home
navigation-page-home = 首页
";

        let out1 = build_martian_ftl(input).expect("build Martian FTL");
        let out2 = build_martian_ftl(input).expect("build Martian FTL deterministically");

        assert_eq!(out1, out2);
        assert!(out1.starts_with(FTL_HEADER));
        assert!(out1.contains("app-title = Craft Port\n"));
        assert!(out1.contains("navigation-page-home = "));
        assert!(!out1.contains("navigation-page-home = 首页"));

        // Verify the generated FTL parses cleanly without syntax errors.
        let parsed = fluent_syntax::parser::parse(out1);
        assert!(
            parsed.is_ok(),
            "generated Martian FTL should be valid Fluent"
        );
    }

    #[test]
    fn test_build_martian_ftl_preserves_placeholders_and_strips_comments() {
        let input = "\
# Source: Deleted { $succeeded } mods, { $failed } failed
instance-mods-toast-deleted-partial = 已删除 { $succeeded } 个模组，{ $failed } 个失败
# Source: Untranslated entry
# untranslated-key = Untranslated entry
";

        let out = build_martian_ftl(input).expect("build Martian FTL");

        assert!(!out.contains("# Source:"));
        assert!(!out.contains("untranslated-key"));
        assert!(out.contains("{ $succeeded }"));
        assert!(out.contains("{ $failed }"));
        assert!(!out.contains("已删除 { $succeeded } 个模组，{ $failed } 个失败"));

        let parsed = fluent_syntax::parser::parse(out)
            .expect("generated Martian FTL with placeholders should parse");
        let messages: Vec<_> = parsed
            .body
            .iter()
            .filter_map(|entry| match entry {
                Entry::Message(msg) => Some(msg),
                _ => None,
            })
            .collect();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].id.name, "instance-mods-toast-deleted-partial");
        assert!(messages[0].comment.is_none());
    }

    #[test]
    fn test_build_martian_ftl_invalid_fluent_syntax_returns_error() {
        let invalid = "broken-key = { $unclosed\n";
        assert!(build_martian_ftl(invalid).is_err());
    }
}
