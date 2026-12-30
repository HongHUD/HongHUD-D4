//! Convert model-local OCR lines to screen coordinates and resolve each candidate
//! target independently before associating it with the card's text stamp.
use super::{
    mark_row, match_core_rows, match_tooltip, weapon_type, AffixIssue, AffixVocabulary, Line,
    OcrResponse, RectI, ScanJob, ScanOutcome, ScanResult, TextStamp,
};

pub(super) fn scan_lines(job: &ScanJob, response: Option<OcrResponse>) -> Result<Vec<Line>, AffixIssue> {
    let OcrResponse { lines, .. } = response.ok_or(AffixIssue::ReadFailed)?;
    let lines: Vec<Line> = lines
        .into_iter()
        .map(|row| Line {
            number_x: row
                .text
                .contains(|c: char| c.is_ascii_digit())
                .then_some(job.crop.x + row.x),
            text: row.text,
            rect: RectI {
                x: job.crop.x + row.x,
                y: job.crop.y + row.y,
                w: row.w,
                h: row.h,
            },
        })
        .collect();
    Ok(lines)
}

pub(super) fn finish_scan(job: &ScanJob, response: Option<OcrResponse>) -> ScanOutcome {
    let lines = scan_lines(job, response)?;
    let fallback;
    let vocabulary = if job.vocabulary.names.is_empty() {
        fallback = AffixVocabulary::new(
            job.targets.iter().flat_map(|t| &t.labels).chain(&job.core).map(String::as_str),
        );
        &fallback
    } else {
        &job.vocabulary
    };
    let (header, views, issue) = match match_tooltip(&lines, &job.targets, job.height) {
        Ok(Some(first)) => {
            let mut views = Vec::with_capacity(first.choices.len());
            for &index in &first.choices {
                let target = &job.targets[index];
                let mut view = first.clone();
                view.target_index = index;
                view.power_target = target.item_power;
                view.total = target.labels.len() + target.unresolved;
                view.unresolved = target.unresolved;
                if first.choices.len() > 1 {
                    view.slot = format!("{} · {}", target.slot, target.name);
                    view.rows.clear();
                    if let Some(check) = &mut view.weapon_type {
                        check.expected = weapon_type(&target.slot).unwrap().0;
                        if check.matched() { view.rows.push(mark_row(first.header.x, first.kind_rect, job.height)); }
                    }
                }
                views.push(match_core_rows(view, target, vocabulary, &lines, job));
            }
            let issue = views.iter().any(|v| !v.complete && !job.targets[v.target_index].labels.is_empty())
                .then_some(AffixIssue::Incomplete);
            (first.header, views, issue)
        }
        Ok(None) => return Ok(None),
        Err((issue, header)) => (header, Vec::new(), Some(issue)),
    };
    let change_bottom = views.iter().flat_map(|v| &v.changes)
        .map(|c| lines[c.line].rect.y).max().unwrap_or(0);
    let mut stamp = TextStamp::new(job, header, &lines, change_bottom);
    stamp.include_socket_regions(job, &views, &lines);
    for &region in views.iter().flat_map(|v| &v.traits.gutters) {
        stamp.include_region(job, region);
    }
    Ok(Some(ScanResult { stamp, views, issue }))
}
