use crate::storage::SessionSummary;

pub struct Hit<'a> {
    pub session: &'a SessionSummary,
    // Original byte offsets for alias, native ID, provider and description.
    pub marks: [Vec<usize>; 4],
    score: usize,
}

pub fn results<'a>(sessions: &'a [SessionSummary], query: &str) -> Vec<Hit<'a>> {
    let query = query.to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut hits = Vec::new();
    'rows: for session in sessions {
        let mut hit = Hit {
            session,
            marks: Default::default(),
            score: 0,
        };
        if !terms.is_empty() {
            let alias = if session.id == session.session_id {
                ""
            } else {
                &session.id
            };
            let fields = [
                alias,
                &session.session_id,
                crate::core::provider_label(&session.provider),
                &session.description,
            ];
            let folded = fields.map(|s| s.chars().flat_map(char::to_lowercase).collect::<String>());
            for term in &terms {
                let Some((score, field, offsets)) = folded
                    .iter()
                    .enumerate()
                    .filter_map(|(i, text)| {
                        match_term(i, text, term).map(|(score, pos)| (score, i, pos))
                    })
                    .max_by_key(|m| m.0)
                else {
                    continue 'rows;
                };
                hit.score += score;
                // Lowercasing can expand a character or change its byte length.
                let mut folded_pos = 0;
                for (index, c) in fields[field].char_indices() {
                    let end = folded_pos + c.to_lowercase().map(char::len_utf8).sum::<usize>();
                    if offsets.iter().any(|p| (folded_pos..end).contains(p)) {
                        hit.marks[field].push(index);
                    }
                    folded_pos = end;
                    if folded_pos > *offsets.last().unwrap() {
                        break;
                    }
                }
            }
        }
        hits.push(hit);
    }
    // Stable sorting preserves starred/recency order on ties.
    if !terms.is_empty() {
        hits.sort_by_key(|hit| std::cmp::Reverse(hit.score));
    }
    hits
}

fn match_term(field: usize, text: &str, term: &str) -> Option<(usize, Vec<usize>)> {
    if let Some(start) = text.find(term) {
        let score = match field {
            0 | 1 if text == term => 100,
            0 if start == 0 => 90,
            0 => 80,
            1 if start == 0 => 75,
            1 => 65,
            2 => 50,
            _ => 40,
        };
        return Some((score, term.char_indices().map(|(i, _)| start + i).collect()));
    }
    // Do not build fuzzy matches out of scattered UUID or provider characters.
    if field != 0 && field != 3 {
        return None;
    }
    let mut chars = text.char_indices();
    let positions = term
        .chars()
        .map(|c| chars.find(|(_, x)| *x == c).map(|(i, _)| i))
        .collect::<Option<Vec<_>>>()?;
    Some((if field == 0 { 60 } else { 10 }, positions))
}
