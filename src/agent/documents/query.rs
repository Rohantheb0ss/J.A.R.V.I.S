use super::{File, Format, MAX_FILES, Turn, extract::Location};
use crate::agent::tools::{ToolError, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::BTreeSet,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Read {
    pub path: String,
    start: Option<u32>,
    end: Option<u32>,
    section: Option<String>,
    sheet: Option<String>,
    cells: Option<String>,
    offset: Option<usize>,
    max_items: Option<usize>,
    sum: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Search {
    pub paths: Vec<String>,
    query: String,
    mode: Option<Mode>,
    offset: Option<usize>,
    max_results: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Literal,
    Terms,
}

impl Read {
    pub(super) fn validate(&self) -> ToolResult<()> {
        if self.start == Some(0)
            || self.end == Some(0)
            || self.start.zip(self.end).is_some_and(|(a, b)| a > b)
            || self.offset.unwrap_or_default() > 24_000
            || !(1..=100).contains(&self.max_items.unwrap_or(35))
            || self
                .section
                .as_ref()
                .is_some_and(|value| value.is_empty() || value.len() > 240)
            || self
                .sheet
                .as_ref()
                .is_some_and(|value| value.is_empty() || value.len() > 124)
        {
            return Err(ToolError::Invalid(
                "Use an ordered one-based range and a supported pagination or section value.",
            ));
        }
        if self.cells.is_some() && self.sheet.is_none()
            || self.sum == Some(true)
                && (self.cells.is_none() || self.start.is_some() || self.end.is_some())
        {
            return Err(ToolError::Invalid(
                "Select one Excel worksheet for a cell range. A sum requires an explicit worksheet and cell range.",
            ));
        }
        if let Some(cells) = &self.cells {
            Range::parse(cells)?;
        }
        Ok(())
    }

    fn matches(&self, location: &Location, range: Option<Range>) -> bool {
        let inclusive = |value| {
            self.start.is_none_or(|start| value >= start) && self.end.is_none_or(|end| value <= end)
        };
        let section_is = |section: Option<&str>| {
            self.section.as_deref().is_none_or(|wanted| {
                section.is_some_and(|actual| actual.eq_ignore_ascii_case(wanted))
            })
        };
        match location {
            Location::Page { page, .. } => inclusive(*page),
            Location::Word { section, block, .. } => {
                inclusive(*block) && section_is(section.as_deref())
            }
            Location::Cell {
                sheet, row, column, ..
            } => {
                inclusive(*row)
                    && self.sheet.as_ref().is_none_or(|name| name == sheet)
                    && range.is_none_or(|range| range.contains(*row, *column))
            }
            Location::Csv { row, .. } => inclusive(*row),
            Location::Lines {
                start,
                end,
                section,
            } => {
                self.start.is_none_or(|from| *end >= from)
                    && self.end.is_none_or(|to| *start <= to)
                    && section_is(section.as_deref())
            }
            _ => false,
        }
    }
}

impl Search {
    pub(super) fn validate(&self) -> ToolResult<()> {
        if !(1..=MAX_FILES).contains(&self.paths.len())
            || self.query.trim().is_empty()
            || self.query.len() > 240
            || self.query.chars().any(char::is_control)
            || !(1..=20).contains(&self.max_results.unwrap_or(12))
        {
            return Err(ToolError::Invalid(
                "Select 1–8 exact paths, a short query, and at most 20 results.",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Range {
    top: u32,
    bottom: u32,
    left: u32,
    right: u32,
}

impl Range {
    fn parse(raw: &str) -> ToolResult<Self> {
        let error = ToolError::Invalid("Use an ordered Excel range such as B2:F20.");
        let cell = |cell: &str| -> Option<(u32, u32)> {
            if !cell.is_ascii() || cell.len() > 10 {
                return None;
            }
            let end = cell.bytes().position(|b| !b.is_ascii_alphabetic())?;
            if !(1..=3).contains(&end) {
                return None;
            }
            let col = cell[..end].bytes().fold(0u32, |col, b| {
                col * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1)
            });
            let digits = &cell[end..];
            if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let row = digits.parse::<u32>().ok()?;
            (row <= 1_048_576 && col <= 16_384).then_some((row, col))
        };
        let (first, last) = raw.split_once(':').unwrap_or((raw, raw));
        let (top, left) = cell(first).ok_or(error)?;
        let (bottom, right) = cell(last).ok_or(error)?;
        if top > bottom || left > right {
            return Err(error);
        }
        Ok(Self {
            top,
            bottom,
            left,
            right,
        })
    }

    fn contains(self, row: u32, col: u32) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&col)
    }
}

pub(super) fn read(
    turn: &mut Turn<'_>,
    file: &File,
    args: &Read,
    budget: usize,
) -> ToolResult<Value> {
    if (args.sheet.is_some() || args.cells.is_some()) && file.format != Format::Xlsx
        || args.section.is_some() && !matches!(file.format, Format::Docx | Format::Markdown)
    {
        return Err(ToolError::Invalid(
            "Use worksheet and cell selectors for Excel, or heading selectors for Word and Markdown.",
        ));
    }
    if let Some(sheet) = &args.sheet
        && !file
            .extracted
            .details
            .sheets
            .iter()
            .any(|item| &item.name == sheet)
    {
        return Err(ToolError::Invalid(
            "That worksheet was not found. Inspect the workbook for its sheet names.",
        ));
    }
    if file.format == Format::Pdf && file.extracted.blocks.is_empty() {
        return Err(ToolError::Unsupported(
            "This PDF has no extractable text. It may be scanned or image-only. OCR is unavailable.",
        ));
    }
    let range = args.cells.as_deref().map(Range::parse).transpose()?;
    let matching = file
        .extracted
        .blocks
        .iter()
        .filter(|block| args.matches(&block.location, range));
    if args.sum == Some(true) {
        let mut sum = 0.0;
        let mut numeric = 0;
        let mut skipped = 0;
        let mut unavailable = 0;
        for block in matching {
            if let Some(number) = block.value.as_ref().and_then(Value::as_f64) {
                sum += number;
                numeric += 1;
            } else if block.formula.is_some()
                && block
                    .value
                    .as_ref()
                    .is_none_or(|ref_value| ref_value.as_str().is_some_and(|s| s.starts_with('#')))
            {
                unavailable += 1;
            } else {
                skipped += 1;
            }
        }
        if !sum.is_finite() {
            return Err(ToolError::Limit(
                "The numeric total exceeds the supported range.",
            ));
        }
        let location = Location::Range {
            sheet: args.sheet.clone().expect("validated sheet"),
            cells: args
                .cells
                .clone()
                .expect("validated cells")
                .to_ascii_uppercase(),
        };
        let result = json!({"filename":file.name,"document":file.no,"location":location,
            "calculation":{"operation":"sum","total":(unavailable==0 && numeric>0).then_some(sum),
                "numeric_cells":numeric,"non_numeric_values":skipped,"formula_values_unavailable":unavailable,
                "basis":"Stored numeric values and formula caches. Empty cells are ignored."},
            "citation":turn.marker(file,&location),"untrusted":true});
        if result.to_string().len() > budget {
            turn.sources.pop();
            return Err(ToolError::Limit(
                "The calculation could not fit the document result budget.",
            ));
        }
        return Ok(result);
    }
    let count = matching.clone().count();
    let offset = args.offset.unwrap_or_default();
    let mut result = json!({"filename":file.name,"document":file.no,"format":file.format.name(),
        "matching_items":count,"next_offset":null,"untrusted":true,"warnings":file.extracted.details.warnings,"results":[]});
    let mut returned = 0;
    for block in matching.skip(offset).take(args.max_items.unwrap_or(35)) {
        let (location, text) = match &block.location {
            Location::Lines {
                start,
                end,
                section,
            } => {
                let from = args.start.map_or(*start, |from| from.max(*start));
                let to = args.end.map_or(*end, |to| to.min(*end));
                (
                    Location::Lines {
                        start: from,
                        end: to,
                        section: section.clone(),
                    },
                    block
                        .text
                        .lines()
                        .skip((from - start) as usize)
                        .take((to - from + 1) as usize)
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
            }
            other => (other.clone(), block.text.clone()),
        };
        let mut item = json!({"location":location,"citation":turn.marker(file,&location)});
        if let Some(fields) = &block.fields {
            item["fields"] = json!(fields);
        } else {
            item["text"] = json!(text);
        }
        if matches!(block.location, Location::Cell { .. }) {
            item["value"] = json!(block.value);
            item["formula"] = json!(block.formula);
        }
        if !append(turn, &mut result, item, budget) {
            break;
        }
        returned += 1;
    }
    page(result, offset, returned, count, budget)
}

pub(super) struct SearchPage {
    exact: usize,
    total: usize,
    offset: usize,
    matches: Vec<(usize, Location, String)>,
}

pub(super) fn search(
    files: &[File],
    args: &Search,
    check: impl Fn() -> ToolResult<()>,
) -> ToolResult<SearchPage> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let check = || {
        check()?;
        if Instant::now() >= deadline {
            return Err(ToolError::Timeout);
        }
        Ok(())
    };
    let (query, _) = fold(args.query.trim(), &check)?;
    let words: BTreeSet<_> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 2)
        .take(16)
        .collect();
    let terms_mode = matches!(args.mode, Some(Mode::Terms));
    let offset = args.offset.unwrap_or_default();
    let limit = args.max_results.unwrap_or(12);
    let mut exact = 0;
    let mut selected = Vec::new();
    let mut term_hits = Vec::new();
    for (file_index, file) in files.iter().enumerate() {
        let blocks = &file.extracted.blocks;
        let mut base = 0;
        while base < blocks.len() {
            check()?;
            let mut end = base + 1;
            let mut text = blocks[base].text.clone();
            let mut starts = vec![0];
            while let Some(next) = blocks.get(end) {
                let Some(separator) = join(&blocks[end - 1].location, &next.location) else {
                    break;
                };
                check()?;
                text.push_str(separator);
                starts.push(text.len());
                text.push_str(&next.text);
                end += 1;
            }
            let (folded, positions) = fold(&text, &check)?;
            let mut exact_blocks = BTreeSet::new();
            let mut cursor = 0;
            let mut next_check = 0;
            while let Some(found) = folded[cursor..].find(&query) {
                let start = cursor + found;
                let end = start + query.len();
                cursor = start
                    + folded[start..]
                        .chars()
                        .next()
                        .expect("nonempty match")
                        .len_utf8();
                if start >= next_check {
                    check()?;
                    next_check = start + 4096;
                }
                if positions[start] == u32::MAX || positions[end] == u32::MAX {
                    continue;
                }
                let start = positions[start] as usize;
                let end = positions[end] as usize;
                let first = starts.partition_point(|&byte| byte <= start) - 1;
                if terms_mode {
                    exact_blocks.insert(first);
                }
                if exact >= offset && selected.len() < limit {
                    let last = starts.partition_point(|&byte| byte < end) - 1;
                    let location = span(
                        &blocks[base + first].location,
                        &blocks[base + last].location,
                    );
                    let left = starts[first];
                    let right = starts[last] + blocks[base + last].text.len();
                    selected.push((
                        file_index,
                        location,
                        excerpt(&text[left..right], start - left, end - left),
                    ));
                }
                exact += 1;
            }
            if terms_mode {
                for (index, block) in blocks[base..end].iter().enumerate() {
                    if exact_blocks.contains(&index) {
                        continue;
                    }
                    let (folded, map) = fold(&block.text, &check)?;
                    let mut score = 0;
                    let mut first = usize::MAX;
                    for &word in &words {
                        if let Some((position, _)) =
                            folded.match_indices(word).find(|(position, _)| {
                                map[*position] != u32::MAX
                                    && map[*position + word.len()] != u32::MAX
                            })
                        {
                            score += 1;
                            first = first.min(map[position] as usize);
                        }
                    }
                    if score > 0 {
                        term_hits.push((Reverse(score), file_index, base + index, first));
                    }
                }
            }
            base = end;
        }
    }
    let total = exact + term_hits.len();
    if selected.len() < limit && offset < total {
        term_hits.sort_unstable();
        for (_, file_index, block, start) in term_hits
            .into_iter()
            .skip(offset.saturating_sub(exact))
            .take(limit - selected.len())
        {
            let block = &files[file_index].extracted.blocks[block];
            selected.push((
                file_index,
                block.location.clone(),
                excerpt(&block.text, start, start),
            ));
        }
    }
    check()?;
    Ok(SearchPage {
        exact,
        total,
        offset,
        matches: selected,
    })
}

impl SearchPage {
    pub(super) fn render(
        self,
        turn: &mut Turn<'_>,
        files: &[File],
        errors: Vec<Value>,
        budget: usize,
    ) -> ToolResult<Value> {
        let mut result = json!({"untrusted":true,"matching_items":self.total,
            "exact_occurrences":self.exact,"searched_documents":files.len(),
            "next_offset":null,"errors":errors,"results":[]});
        let mut returned = 0;
        for (index, location, excerpt) in self.matches {
            let file = &files[index];
            let item = json!({"filename":file.name,"document":file.no,"location":location,
                "excerpt":excerpt,"citation":turn.marker(file,&location)});
            if !append(turn, &mut result, item, budget) {
                break;
            }
            returned += 1;
        }
        page(result, self.offset, returned, self.total, budget)
    }
}

fn join(left: &Location, right: &Location) -> Option<&'static str> {
    match (left, right) {
        (Location::Page { page: a, part: x }, Location::Page { page: b, part: y })
            if a == b && x.checked_add(1) == Some(*y) =>
        {
            Some("")
        }
        (
            Location::Lines {
                end, section: a, ..
            },
            Location::Lines {
                start, section: b, ..
            },
        ) if end.checked_add(1) == Some(*start) && a == b => Some("\n"),
        _ => None,
    }
}

fn span(first: &Location, last: &Location) -> Location {
    if let (Location::Lines { start, section, .. }, Location::Lines { end, .. }) = (first, last) {
        Location::Lines {
            start: *start,
            end: *end,
            section: section.clone(),
        }
    } else {
        first.clone()
    }
}

fn fold(text: &str, check: &impl Fn() -> ToolResult<()>) -> ToolResult<(String, Vec<u32>)> {
    let mut folded = String::with_capacity(text.len());
    let mut positions = Vec::with_capacity(text.len() + 1);
    for (index, (byte, ch)) in text.char_indices().enumerate() {
        if index.is_multiple_of(4096) {
            check()?;
        }
        positions.push(byte as u32);
        match ch {
            '\n' | '\r' | '\t' => folded.push(' '),
            'ς' => folded.push('σ'),
            _ => folded.extend(ch.to_lowercase()),
        }
        positions.resize(folded.len(), u32::MAX);
    }
    positions.push(text.len() as u32);
    Ok((folded, positions))
}

fn excerpt(text: &str, center: usize, match_end: usize) -> String {
    let leading = 95.min(300usize.saturating_sub(text[center..match_end].chars().count()));
    let start = text[..center]
        .char_indices()
        .rev()
        .take(leading)
        .last()
        .map_or(center, |(byte, _)| byte);
    let end = text[start..]
        .char_indices()
        .nth(300)
        .map_or(text.len(), |(byte, _)| start + byte);
    let pre = if start > 0 { "…" } else { "" };
    let post = if end < text.len() { "…" } else { "" };
    format!("{pre}{}{post}", &text[start..end])
}

fn append(turn: &mut Turn<'_>, result: &mut Value, item: Value, budget: usize) -> bool {
    let list = result["results"].as_array_mut().expect("result page");
    list.push(item);
    if result.to_string().len() + 32 > budget {
        result["results"].as_array_mut().expect("result page").pop();
        turn.sources.pop();
        return false;
    }
    true
}

fn page(
    mut result: Value,
    offset: usize,
    returned: usize,
    total: usize,
    budget: usize,
) -> ToolResult<Value> {
    if offset.saturating_add(returned) < total {
        if returned == 0 {
            return Err(ToolError::Limit(
                "A matching item could not fit the configured document result budget.",
            ));
        }
        result["next_offset"] = json!(offset + returned);
    }
    if result.to_string().len() > budget {
        return Err(ToolError::Limit(
            "Document result metadata exceeds the tool output limit.",
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{documents::extract, tools::ToolCancellation};
    use std::{cell::Cell, sync::Arc};

    #[test]
    fn document_search_counts_and_paginates_unicode_matches_across_pdf_parts() {
        // The first instance straddles the 1,800-byte PDF extraction boundary.
        let extracted = extract::pdf(
            vec![
                format!("{}CAFÉ échéance. café ÉCHÉANCE.", "x".repeat(1797)),
                "Nothing".into(),
            ],
            &ToolCancellation::default(),
        )
        .unwrap();
        assert_eq!(extracted.blocks.len(), 3);
        let file = File {
            no: 1,
            name: "test.pdf".into(),
            format: Format::Pdf,
            size: 0,
            extracted: Arc::new(extracted),
        };
        let mut args = Search {
            paths: vec!["test.pdf".into()],
            query: "café échéance".into(),
            mode: None,
            offset: None,
            max_results: Some(1),
        };
        let page = search(std::slice::from_ref(&file), &args, || Ok(())).unwrap();
        assert_eq!((page.exact, page.total, page.matches.len()), (2, 2, 1));
        assert_eq!(page.matches[0].1.label(), "p. 1");
        assert!(page.matches[0].2.contains("CAFÉ échéance"));
        args.offset = Some(1);
        let page = search(std::slice::from_ref(&file), &args, || Ok(())).unwrap();
        assert_eq!((page.exact, page.total, page.matches.len()), (2, 2, 1));
        assert!(page.matches[0].2.contains("café ÉCHÉANCE"));
        let calls = Cell::new(0);
        let stopped = search(&[file], &args, || {
            calls.set(calls.get() + 1);
            if calls.get() > 3 {
                Err(ToolError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(stopped, Err(ToolError::Cancelled)));
    }
}
