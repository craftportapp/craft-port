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
