//! What the runner must know about a model. "Costs of the models" in `docs/next-steps.md`
//! has the prices that the weights come from.
use crate::{Conversation, tokens::Weights};

pub struct Model {
    /// The full name. Claude Code says it in the first message of each process.
    pub name: &'static str,
    pub weights: Weights,
    /// The price of a million new input tokens, and so of a million weighted ones.
    pub dollars_for_a_million: f64,
    pub conversation: Option<Conversation>,
}

/// All of them cost the same for input, output and writing, compared with new input.
const fn weights(cache_read: f64) -> Weights {
    Weights {
        input: 1.0,
        output: 5.0,
        cache_read,
        cache_write_5_minutes: 1.25,
        cache_write_1_hour: 2.0,
    }
}

const MODELS: [Model; 3] = [
    Model {
        name: "claude-haiku-5-5",
        weights: weights(0.1),
        dollars_for_a_million: 0.10,
        // Prompts above 100,000 tokens cost five times more.
        conversation: Some(Conversation {
            note_at: 80_000,
            end_at: 90_000,
        }),
    },
    Model {
        name: "claude-sonnet-5-6",
        weights: weights(0.05),
        dollars_for_a_million: 2.0,
        conversation: None,
    },
    Model {
        name: "claude-opus-5-6",
        weights: weights(0.05),
        dollars_for_a_million: 4.0,
        conversation: None,
    },
];

pub fn find(name: &str) -> Result<Model, String> {
    let known = MODELS.map(|model| model.name).join(", ");
    let mut models = MODELS.into_iter();
    models
        .find(|model| model.name == name)
        .ok_or_else(|| format!("nobody wrote down what {name} costs. Known are {known}"))
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::{Open, Settings, process::CacheTime};

    fn settings(model: &str) -> Result<Settings, String> {
        let open = Open { group_size: 1 };
        Settings::new(
            "claude".into(),
            "1",
            model,
            crate::Effort::Medium,
            1.0,
            1.0,
            open,
        )
    }

    /// The decided values, written again.
    #[test]
    fn a_run_starts_with_the_decided_settings() {
        let haiku = settings("claude-haiku-5-5").unwrap();
        assert_eq!(haiku.agents, 4);
        assert_eq!(
            (
                haiku.stuck_after.as_secs(),
                haiku.stop_time.as_secs(),
                haiku.attempts
            ),
            (300, 60, 2)
        );
        assert_eq!(haiku.cache, CacheTime::FiveMinutes);
        assert_eq!(haiku.retry_after.as_secs(), 900);
        assert_eq!(haiku.give_up_after.as_secs(), 21_600);
        let conversation = haiku.conversation.unwrap();
        assert_eq!(
            (conversation.note_at, conversation.end_at),
            (80_000, 90_000)
        );
        for (model, cache_read, dollars) in [
            ("claude-haiku-5-5", 0.1, 0.10),
            ("claude-sonnet-5-6", 0.05, 2.0),
            ("claude-opus-5-6", 0.05, 4.0),
        ] {
            let settings = settings(model).unwrap();
            let expected = Weights {
                input: 1.0,
                output: 5.0,
                cache_read,
                cache_write_5_minutes: 1.25,
                cache_write_1_hour: 2.0,
            };
            assert_eq!(settings.weights, expected, "{model}");
            assert_eq!(settings.dollars_for_a_million, dollars, "{model}");
            assert_eq!(settings.conversation.is_some(), model.contains("haiku"));
        }
        assert!(settings("haiku").unwrap_err().contains("claude-haiku-5-5"));
    }
}
