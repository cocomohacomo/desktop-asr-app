//! 辞書の語の CSV（取り込み）。
//!
//! - 文字コードは UTF-8（BOM 可）か、BOM 付きの UTF-16。Excel なら「CSV UTF-8」で保存する。
//! - 区切りはカンマ。1 行目にカンマが無くタブがあればタブ区切り（TSV）として読む。
//! - 1 行目が見出し（用語・読み・別名・カテゴリ・重み、または term・reading・aliases・
//!   category・boost）なら列の名前で読む。見出しが無ければこの順に並んでいるものとする。
//! - 別名は「、」か「|」で区切る。空の行は飛ばす。
//!
//! 書き出しは UI が同じ形（見出し付き、別名は「、」区切り、UTF-8 BOM 付き）で作る。

use messages::tr;
use std::path::Path;

use store::Term;

/// 読み込む CSV の大きさの上限。
pub const MAX_CSV_BYTES: u64 = 16 * 1024 * 1024;

/// 大きすぎる CSV を断る文。
pub(crate) fn too_large() -> String {
    tr!(
        "appDictionaryCsv.readPath2",
        max = MAX_CSV_BYTES / 1024 / 1024
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Term,
    Reading,
    Aliases,
    Category,
    Boost,
}

const ORDER: [Column; 5] = [
    Column::Term,
    Column::Reading,
    Column::Aliases,
    Column::Category,
    Column::Boost,
];

fn header_column(name: &str) -> Option<Column> {
    // 「別名1」「表示ゆらぎ 2」のような番号付きの列も同じ列として読む（何列でもよい）。
    let name = name
        .trim()
        .trim_end_matches(|c: char| c.is_ascii_digit() || ('０'..='９').contains(&c) || c == ' ')
        .to_lowercase();
    match name.as_str() {
        "用語" | "表記" | "term" | "word" => Some(Column::Term),
        "読み" | "よみ" | "reading" | "yomi" => Some(Column::Reading),
        "別名" | "誤記" | "表示ゆらぎ" | "ゆらぎ" | "表記ゆれ" | "aliases" | "alias"
        | "variants" => Some(Column::Aliases),
        "カテゴリ" | "カテゴリー" | "分類" | "category" => Some(Column::Category),
        "重み" | "boost" | "weight" => Some(Column::Boost),
        _ => None,
    }
}

/// ファイルを読んで文字列にする。
pub fn read_path(path: &Path) -> Result<String, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| tr!("appDictionaryCsv.readPath", e = e))?
        .len();
    if size > MAX_CSV_BYTES {
        return Err(too_large());
    }
    let bytes = std::fs::read(path).map_err(|e| tr!("appDictionaryCsv.readPath3", e = e))?;
    decode(&bytes)
}

/// バイト列を文字列にする（UTF-8・BOM 付き UTF-16）。
pub fn decode(bytes: &[u8]) -> Result<String, String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return utf8(rest);
    }
    let utf16 = |little: bool, rest: &[u8]| {
        // 途中で切れたファイル。終わりの 1 バイトを黙って捨てない。
        if rest.len() % 2 != 0 {
            return Err(tr!("appDictionaryCsv.decode").to_string());
        }
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| {
                if little {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        String::from_utf16(&units).map_err(|_| tr!("appDictionaryCsv.decode").to_string())
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(true, rest);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(false, rest);
    }
    utf8(bytes)
}

fn utf8(bytes: &[u8]) -> Result<String, String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| tr!("appDictionaryCsv.utf8").to_string())
}

/// CSV の行をセルに分ける（引用符・引用符の中の改行・"" を扱う）。各行の行番号（1 始まり）も返す。
fn records(text: &str, delimiter: char) -> Result<Vec<(usize, Vec<String>)>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut line = 1usize;
    let mut row_line = 1usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = false,
                '\n' => {
                    line += 1;
                    cell.push('\n');
                }
                _ => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() => quoted = true,
            c if c == delimiter => row.push(std::mem::take(&mut cell)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push((row_line, std::mem::take(&mut row)));
                line += 1;
                row_line = line;
            }
            _ => cell.push(c),
        }
    }
    if quoted {
        return Err(tr!("appDictionaryCsv.records", row_line = row_line));
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push((row_line, row));
    }
    Ok(rows)
}

/// CSV の本文を語にする。1 行でも規則に合わなければ、その行番号と理由を返す。
pub fn parse(text: &str) -> Result<Vec<Term>, String> {
    let first = text.lines().next().unwrap_or_default();
    let delimiter = if !first.contains(',') && first.contains('\t') {
        '\t'
    } else {
        ','
    };
    let mut rows = records(text, delimiter)?;
    rows.retain(|(_, cells)| cells.iter().any(|c| !c.trim().is_empty()));
    let mut columns: Vec<Option<Column>> = ORDER.iter().copied().map(Some).collect();
    if let Some((_, head)) = rows.first() {
        let named: Vec<Option<Column>> = head.iter().map(|c| header_column(c)).collect();
        if named.contains(&Some(Column::Term)) {
            columns = named;
            rows.remove(0);
        }
    }
    let mut terms: Vec<Term> = Vec::with_capacity(rows.len());
    for (line, cells) in rows {
        let mut term = Term {
            term: String::new(),
            reading: None,
            aliases: Vec::new(),
            boost: None,
            category: None,
        };
        for (cell, column) in cells.iter().zip(&columns) {
            let value = cell.trim();
            let Some(column) = column else { continue };
            if value.is_empty() {
                continue;
            }
            match column {
                Column::Term => value.clone_into(&mut term.term),
                Column::Reading => term.reading = Some(value.to_owned()),
                Column::Aliases => {
                    // 別名の列が複数あれば足し合わせる（同じ表記は 1 つにする）。
                    for alias in value.split(['、', '|']).map(str::trim) {
                        if !alias.is_empty() && !term.aliases.iter().any(|a| a == alias) {
                            term.aliases.push(alias.to_owned());
                        }
                    }
                }
                Column::Category => term.category = Some(value.to_owned()),
                Column::Boost => {
                    let boost: f32 = value
                        .parse()
                        .map_err(|_| tr!("appDictionaryCsv.parse", line = line, value = value))?;
                    term.boost = Some(boost);
                }
            }
        }
        if term.term.is_empty() {
            return Err(tr!("appDictionaryCsv.parse2", line = line));
        }
        store::check_term(&term).map_err(|e| tr!("appDictionaryCsv.parse3", line = line, e = e))?;
        if let Some(previous) = terms.iter().position(|t| t.term == term.term) {
            return Err(tr!(
                "appDictionaryCsv.parse4",
                line = line,
                term = term.term,
                previous = previous + 1
            ));
        }
        terms.push(term);
    }
    if terms.is_empty() {
        return Err(tr!("appDictionaryCsv.parse5").into());
    }
    Ok(terms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_header_in_any_order_quotes_and_aliases() {
        let text = "\u{feff}カテゴリ,用語,読み,別名,重み\r\n人名,\"山田, 太郎\",やまだたろう,山田太朗、山田太良,2.5\r\n\r\n,音声認識,,,\r\n";
        let terms = parse(text).unwrap();
        assert_eq!(terms.len(), 2);
        assert_eq!(terms[0].term, "山田, 太郎");
        assert_eq!(terms[0].reading.as_deref(), Some("やまだたろう"));
        assert_eq!(terms[0].aliases, ["山田太朗", "山田太良"]);
        assert_eq!(terms[0].category.as_deref(), Some("人名"));
        assert_eq!(terms[0].boost, Some(2.5));
        assert_eq!(terms[1].category, None);
    }

    #[test]
    fn several_alias_columns_add_up() {
        let terms =
            parse("用語,表示ゆらぎ1,表示ゆらぎ2,別名\nサーバー,サーバ,鯖,サーバ|server\n").unwrap();
        assert_eq!(terms[0].aliases, ["サーバ", "鯖", "server"]);
    }

    #[test]
    fn without_a_header_columns_are_positional_and_tabs_work() {
        let terms = parse("音声認識\tおんせいにんしき\n議事録\n").unwrap();
        assert_eq!(terms[0].reading.as_deref(), Some("おんせいにんしき"));
        assert_eq!(terms[1].term, "議事録");
    }

    #[test]
    fn a_bad_row_names_its_line_and_nothing_is_returned() {
        let error = parse("用語,読み\nよい語,よみ\n悪い語,ABC\n").unwrap_err();
        assert!(error.starts_with("3 行目"), "{error}");
        let error = parse("用語\nA\nA\n").unwrap_err();
        assert!(error.contains("重なって"), "{error}");
        assert!(parse("用語,読み\n").is_err());
        assert!(parse("\"閉じない\n").is_err());
    }

    #[test]
    fn shared_validation_fixtures_match_mock_parser() {
        #[derive(serde::Deserialize)]
        struct Fixture {
            name: String,
            csv: String,
            accepted: bool,
        }
        let fixtures: Vec<Fixture> = serde_json::from_str(include_str!(
            "../../../tests/fixtures/dictionary-csv-validation.json"
        ))
        .unwrap();
        for fixture in fixtures {
            assert_eq!(
                parse(&fixture.csv).is_ok(),
                fixture.accepted,
                "{}",
                fixture.name
            );
        }
    }

    #[test]
    fn decodes_utf16_and_rejects_other_encodings() {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "用語\n議事録".encode_utf16() {
            bytes.extend(unit.to_le_bytes());
        }
        assert_eq!(decode(&bytes).unwrap(), "用語\n議事録");
        // 1 文字の途中で切れたファイル。
        bytes.push(0x42);
        assert!(decode(&bytes).is_err());
        // Shift_JIS の「議」(0x8B 0x63) は UTF-8 として読めない。
        assert!(decode(&[0x8B, 0x63]).unwrap_err().contains("UTF-8"));
    }
}
