//! Read the line-oriented `DataFile` subset. Keep token boundaries, not just
//! spellings: a quoted line of dialogue is one token even when it says `set`.
use camino::Utf8Path;
use lintpile_core::{LineIndex, Location, Span};

pub(super) struct Row<'a> {
    pub tokens: Vec<&'a str>,
    pub parent: Option<usize>,
    last: Span,
}

pub(super) struct Data<'a> {
    pub rows: Vec<Row<'a>>,
    path: &'a Utf8Path,
    text: &'a str,
    index: LineIndex,
}

impl<'a> Data<'a> {
    pub fn parse(path: &'a Utf8Path, text: &'a str) -> Option<Self> {
        let mut rows = Vec::new();
        let mut parents: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        for raw in text.split_inclusive('\n') {
            let end = start + raw.len();
            let line = raw.trim_start_matches([' ', '\t']);
            let indent = raw.len() - line.len();
            start = end;
            let (tokens, last) = tokenize(line, end)?;
            if tokens.is_empty() {
                continue;
            }
            while parents.last().is_some_and(|(depth, _)| *depth >= indent) {
                parents.pop();
            }
            let parent = parents.last().map(|(_, i)| *i);
            parents.push((indent, rows.len()));
            rows.push(Row {
                tokens,
                parent,
                last,
            });
        }
        Some(Self {
            rows,
            path,
            text,
            index: LineIndex::new(text),
        })
    }

    pub fn location(&self, row: &Row<'_>) -> Location {
        Location::file(self.path).with_span(
            row.last,
            Some(self.index.line_col(self.text, row.last.start)),
        )
    }

    pub fn parent(&self, row: &Row<'_>) -> Option<&Row<'a>> {
        self.rows.get(row.parent?)
    }
}

fn tokenize(mut line: &str, end: usize) -> Option<(Vec<&str>, Span)> {
    let mut tokens = Vec::new();
    let mut last = Span::new(end, end);
    loop {
        line = line.trim_start_matches(|c: char| c <= ' ');
        let Some(first) = line.chars().next() else {
            break;
        };
        if first == '#' {
            break;
        }
        let quoted = matches!(first, '"' | '`');
        if quoted {
            line = &line[1..];
        }
        let len = if quoted {
            line.find(first)?
        } else {
            line.find(|c: char| c <= ' ').unwrap_or(line.len())
        };
        let start = end - line.len();
        last = Span::new(start, start + len);
        tokens.push(&line[..len]);
        line = &line[len + usize::from(quoted)..];
    }
    Some((tokens, last))
}
