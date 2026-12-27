//! Argument suggestion matching for rejected MCP tool parameters.

fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a_bytes = a.as_bytes();
    let b_bytes = b.as_bytes();
    let mut dp = vec![vec![0; b_bytes.len() + 1]; a_bytes.len() + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, val) in dp[0].iter_mut().enumerate() {
        *val = j;
    }
    for (i, &ca) in a_bytes.iter().enumerate() {
        for (j, &cb) in b_bytes.iter().enumerate() {
            if ca == cb {
                dp[i + 1][j + 1] = dp[i][j];
            } else {
                dp[i + 1][j + 1] = 1 + dp[i][j].min(dp[i + 1][j]).min(dp[i][j + 1]);
            }
        }
    }
    dp[a_bytes.len()][b_bytes.len()]
}

pub(super) fn find_suggestions<'a>(
    rejected: &[String],
    allowed: &[&'a str],
) -> Vec<(String, &'a str)> {
    let mut suggestions = Vec::new();
    for rej in rejected {
        let rej_lower = rej.to_lowercase();
        let mut best: Option<(&'a str, usize)> = None;
        for &cand in allowed {
            let cand_lower = cand.to_lowercase();
            if cand_lower.contains(&rej_lower) || rej_lower.contains(&cand_lower) {
                let dist = cand_lower.len().abs_diff(rej_lower.len());
                if best.as_ref().is_none_or(|(_, d)| dist < *d) {
                    best = Some((cand, dist));
                }
            } else {
                let dist = levenshtein_distance(&rej_lower, &cand_lower);
                let threshold = (cand.len() / 2).max(2);
                if dist <= threshold && best.as_ref().is_none_or(|(_, d)| dist < *d) {
                    best = Some((cand, dist));
                }
            }
        }
        if let Some((cand, _)) = best {
            suggestions.push((rej.clone(), cand));
        }
    }
    suggestions
}
