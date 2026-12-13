use super::{LiteralIndex, MAX_PARTNERS};
use crate::db::lint::types::StringTestFact;
use crate::models::string_test_facts::{StringTest, StringTestForm, StringTests};

/// One identical literal set across two large modules: partner selection compares member modules a logarithmic
/// number of times per probe instead of scanning the set, under full and interleaved lint scopes.
#[test]
fn identical_set_partner_selection_is_bounded_per_probe() {
    const PER_MODULE: usize = 512;
    let tests = StringTests {
        count: 3,
        error_texts: 0,
        tests: ["x", "y", "z"]
            .map(|literal| StringTest {
                form: StringTestForm::Equals,
                literal: literal.to_owned(),
                error_text: false,
            })
            .into(),
    };
    let facts: Vec<StringTestFact> = (0..2 * PER_MODULE)
        .map(|i| StringTestFact {
            qualname: format!("f{i}"),
            path: format!("m{}.py", i / PER_MODULE),
            line: i + 1,
            module: format!("m{}", i / PER_MODULE),
            tests: tests.clone(),
        })
        .collect();
    // (every `step`-th callable in scope, eligible partners of a probe in m0 / m1, first listed partner of each)
    let rows = [
        (1, [PER_MODULE, 0], [PER_MODULE, 0]),
        (2, [PER_MODULE, PER_MODULE / 2], [PER_MODULE, 1]),
    ];
    for (step, eligible, first_listed) in rows {
        let (name, in_scope) = (format!("step {step}"), |i: usize| i.is_multiple_of(step));
        let index = LiteralIndex::new(&facts, 3, 60, in_scope);
        let mut probes = 0;
        for probe in (0..facts.len()).filter(|&i| in_scope(i)) {
            probes += 1;
            let (partners, count) = index.partners(probe, 60);
            let module = probe / PER_MODULE;
            assert_eq!(count, eligible[module], "{name}: probe {probe} eligible");
            assert_eq!(
                partners.len(),
                count.min(MAX_PARTNERS),
                "{name}: probe {probe}"
            );
            if let Some(&(first, common, smaller)) = partners.first() {
                assert_eq!(
                    (first, common, smaller),
                    (first_listed[module], 3, 3),
                    "{name}"
                );
                assert!(
                    partners.iter().all(|p| p.0 / PER_MODULE != module),
                    "{name}"
                );
                assert!(partners.windows(2).all(|w| w[0].0 < w[1].0), "{name}");
            }
        }
        let per_probe = 4 * (facts.len().ilog2() as usize + 2);
        assert!(
            index.inspected.get() <= probes * per_probe,
            "{name}: {} module comparisons exceed {probes} probes x {per_probe}",
            index.inspected.get()
        );
    }
}
