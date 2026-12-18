use tree_sitter::Parser;

pub(super) struct SearchBudget {
    pub(super) deadline: Option<std::time::Instant>,
    remaining: usize,
    pub(super) exhausted: bool,
}

impl SearchBudget {
    pub(super) fn unbounded() -> Self {
        Self {
            deadline: None,
            remaining: 0,
            exhausted: false,
        }
    }

    pub(super) fn bounded(query_deadline: std::time::Instant) -> Self {
        let file_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        Self {
            deadline: Some(query_deadline.min(file_deadline)),
            remaining: 1_000_000,
            exhausted: false,
        }
    }

    pub(super) fn step(&mut self) -> bool {
        let Some(deadline) = self.deadline else {
            return true;
        };
        if self.exhausted || self.remaining == 0 || std::time::Instant::now() >= deadline {
            self.exhausted = true;
            return false;
        }
        self.remaining -= 1;
        true
    }

    pub(super) fn prepare_parser(&mut self, parser: &mut Parser) -> bool {
        if !self.step() {
            return false;
        }
        if let Some(deadline) = self.deadline {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            parser.set_timeout_micros(
                u64::try_from(remaining.as_micros()).map_or(u64::MAX, |m| m.max(1)),
            );
        }
        true
    }
}
