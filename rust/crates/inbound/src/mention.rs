//! `@skill` mentions in phone prompts.
//!
//! A mention is `@` followed by a registered skill id, not directly after a
//! word character, so an email stays text. The id is matched exactly and the
//! longest id wins, so `@herdr-app` never resolves as `@herdr`. Offsets are
//! UTF-16 units, the form the web composer stores and the TUI converts to
//! cells. An unknown name stays plain text.

use ntfy_relay_core::adapter::{PromptSkill, Skill};

pub fn resolve_mentions(text: &str, skills: &[Skill]) -> Vec<PromptSkill> {
    if skills.is_empty() || !text.contains('@') {
        return Vec::new();
    }
    let mut ordered: Vec<&Skill> = skills.iter().collect();
    ordered.sort_by(|left, right| {
        right
            .id
            .len()
            .cmp(&left.id.len())
            .then_with(|| left.id.cmp(&right.id))
    });

    let mut mentions: Vec<PromptSkill> = Vec::new();
    for (index, character) in text.char_indices() {
        if character != '@' || follows_a_word(text, index) {
            continue;
        }
        let rest = &text[index + 1..];
        let Some(skill) = ordered.iter().find(|skill| {
            rest.strip_prefix(skill.id.as_str())
                .is_some_and(|tail| !tail.chars().next().is_some_and(is_id_char))
        }) else {
            continue;
        };
        if mentions.iter().any(|mention| mention.id == skill.id) {
            continue;
        }
        let start = text[..index].encode_utf16().count();
        let text = format!("@{}", skill.id);
        mentions.push(PromptSkill {
            id: skill.id.clone(),
            start,
            end: start + text.encode_utf16().count(),
            text,
        });
    }
    mentions
}

fn follows_a_word(text: &str, index: usize) -> bool {
    text[..index].chars().next_back().is_some_and(is_id_char)
}

fn is_id_char(character: char) -> bool {
    character.is_alphanumeric() || character == '-' || character == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(id: &str) -> Skill {
        Skill {
            id: id.to_string(),
            name: id.to_string(),
        }
    }

    #[test]
    fn a_known_id_becomes_an_at_mention() {
        let mentions = resolve_mentions("run @anikit now", &[skill("anikit")]);
        assert_eq!(
            mentions,
            vec![PromptSkill {
                id: "anikit".to_string(),
                start: 4,
                end: 11,
                text: "@anikit".to_string(),
            }]
        );
    }

    #[test]
    fn the_longest_id_wins_and_duplicates_collapse() {
        let skills = [skill("herdr"), skill("herdr-app")];
        let mentions = resolve_mentions("@herdr-app and @herdr-app, @herdr", &skills);
        assert_eq!(mentions.len(), 2);
        assert_eq!(mentions[0].id, "herdr-app");
        assert_eq!(mentions[0].text, "@herdr-app");
        assert_eq!(mentions[1].id, "herdr");
    }

    #[test]
    fn unknown_and_embedded_names_stay_text() {
        let skills = [skill("anikit")];
        assert!(resolve_mentions("mail me@anikit.dev", &skills).is_empty());
        assert!(resolve_mentions("@anikit-extra", &skills).is_empty());
        assert!(resolve_mentions("@Anikit", &skills).is_empty());
    }

    #[test]
    fn a_mention_may_follow_punctuation() {
        let mentions = resolve_mentions("use (@qr) here", &[skill("qr")]);
        assert_eq!(mentions[0].start, 5);
        assert_eq!(mentions[0].end, 8);
    }

    #[test]
    fn offsets_count_utf16_units() {
        let mentions = resolve_mentions("\u{1f600} @qr", &[skill("qr")]);
        assert_eq!(mentions[0].start, 3);
        assert_eq!(mentions[0].end, 6);
    }
}
