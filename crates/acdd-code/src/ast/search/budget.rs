use tree_sitter::Parser;

/// Steps between deadline clock reads; a bounded budget starts at a multiple of it, so its first step reads the clock.
const CLOCK_STRIDE: usize = 64;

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
        let file_deadline =
            std::time::Instant::now() + acdd_core::contracts::limits::ast::AST_FILE_SEARCH_TIMEOUT;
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
        // The clock is read on the first step and then every `CLOCK_STRIDE` steps; the step count stays exact.
        let clock_due = self.remaining.is_multiple_of(CLOCK_STRIDE);
        if self.exhausted
            || self.remaining == 0
            || (clock_due && std::time::Instant::now() >= deadline)
        {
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
            #[expect(
                deprecated,
                reason = "tree-sitter 0.25 retains set_timeout_micros until ast search migrates to parse_with_options"
            )]
            parser.set_timeout_micros(
                u64::try_from(remaining.as_micros()).map_or(u64::MAX, |m| m.max(1)),
            );
        }
        true
    }
}
