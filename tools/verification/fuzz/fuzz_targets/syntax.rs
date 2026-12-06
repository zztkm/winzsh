#![no_main]

#[allow(dead_code)] // This target uses syntax without filesystem command lookup.
#[path = "../../../../src/syntax.rs"]
mod syntax;

use libfuzzer_sys::fuzz_target;
use syntax::{Condition, Word};

fuzz_target!(|bytes: &[u8]| {
    // The parser only receives UTF-8, but any byte input can exercise it
    // after conversion. No generated text is executed or passed to the OS.
    let line = String::from_utf8_lossy(bytes);
    let expand = |word: &Word| word.expand(r"C:\User Home\", |name| format!("日本 {name} | > \""));
    if let Ok(program) = syntax::parse(&line) {
        if let Some((condition, _)) = program.first() {
            assert!(matches!(condition, Condition::Always));
        }
        for (_, pipeline) in program {
            assert!(!pipeline.is_empty());
            for command in pipeline {
                assert!(!command.words.is_empty());
                for word in command
                    .words
                    .iter()
                    .chain(command.redirects.iter().map(|(_, word)| word))
                {
                    let _ = expand(word);
                }
            }
        }
    }
    if let Ok(words) = syntax::alias_words(&line) {
        assert!(!words.is_empty());
        for word in &words {
            let _ = expand(word);
        }
    }
});
