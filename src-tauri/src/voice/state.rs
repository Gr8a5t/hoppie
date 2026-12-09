use crate::events::BubbleState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    NetworkOrTimeout,
    RateLimited,
    KeyRejected,
    KeyMissing,
    NoSpeech,
    MicInputSaturated,
    RecordingFailed,
    TranscriptionFailed,
    LlmFailed,
    TtsUnavailable,
    TtsTermsNotAccepted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Summon,
    StageComplete,
    PlaybackFinished,
    UiClosed,
    MoveRequested,
    Failed(Failure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Closed,
    Listening,
    Thinking,
    Speaking,
    Idle,
    Error,
}

impl State {
    pub(super) fn bubble(self) -> BubbleState {
        match self {
            Self::Closed | Self::Idle => BubbleState::Idle,
            Self::Listening => BubbleState::Listening,
            Self::Thinking => BubbleState::Thinking,
            Self::Speaking => BubbleState::Speaking,
            Self::Error => BubbleState::Error,
        }
    }
}

pub(super) fn next_state(state: State, event: Event) -> State {
    use Event::*;
    use State::*;

    match (state, event) {
        (_, UiClosed | MoveRequested) => Closed,
        (_, Failed(_)) => Error,
        (Closed, Summon) => Listening,
        (Listening, Summon | StageComplete) => Thinking,
        (Thinking, StageComplete) => Speaking,
        (Speaking, StageComplete) => Idle,
        (Thinking | Speaking, PlaybackFinished) => Idle,
        (state, PlaybackFinished) => state,
        (Thinking | Speaking, Summon) | (Idle | Error, Summon | StageComplete) => Closed,
        (Closed, StageComplete) => Closed,
    }
}

#[cfg(test)]
mod tests {
    use super::{Event::*, State::*, *};

    #[test]
    fn normal_turn() {
        let mut state = Closed;
        for (event, expected) in [
            (Summon, Listening),
            (StageComplete, Thinking),
            (StageComplete, Speaking),
            (StageComplete, Idle),
            (StageComplete, Closed),
        ] {
            state = next_state(state, event);
            assert_eq!(state, expected);
        }
    }

    #[test]
    fn summon_ends_listening_early() {
        assert_eq!(next_state(Listening, Summon), Thinking);
    }

    #[test]
    fn summon_cancels_thinking() {
        assert_eq!(next_state(Thinking, Summon), Closed);
    }

    #[test]
    fn summon_cancels_speaking() {
        assert_eq!(next_state(Speaking, Summon), Closed);
    }

    #[test]
    fn ui_exit_resets_any_turn_to_idle() {
        for state in [Listening, Thinking, Speaking, Idle, Error] {
            let closed = next_state(state, UiClosed);
            assert_eq!(closed, Closed);
            assert_eq!(closed.bubble(), BubbleState::Idle);
        }
    }

    #[test]
    fn two_accepted_summons_advance_the_same_turn() {
        let first = next_state(Closed, Summon);
        assert_eq!(first, Listening);
        assert_eq!(next_state(first, Summon), Thinking);
    }

    #[test]
    fn a_failure_shows_error_then_closes() {
        let state = next_state(Listening, Failed(Failure::NoSpeech));
        assert_eq!(state.bubble(), BubbleState::Error);
        assert_eq!(next_state(state, StageComplete), Closed);
    }
}
