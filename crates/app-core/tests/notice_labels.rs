//! R29-4: コアが出す全ての Notice コードに、画面の見出し（`noticeLabels.ts`）がある。
//! 見出しの無いコードは「お知らせ」になり、重要な失敗が埋もれるため。

use std::path::{Path, PathBuf};

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprCall, ExprStruct, ExprTuple, ImplItem, Item, Member, Meta,
    Path as SynPath, TraitItem,
};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

fn is_test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attribute| {
        attribute.path().is_ident("test")
            || matches!(
                &attribute.meta,
                Meta::List(meta) if meta.path.is_ident("cfg") && meta.tokens.to_string() == "test"
            )
    })
}

fn path_ends_with(path: &SynPath, parent: &str, name: &str) -> bool {
    let mut segments = path.segments.iter().rev();
    segments.next().is_some_and(|segment| segment.ident == name)
        && segments
            .next()
            .is_some_and(|segment| segment.ident == parent)
}

#[derive(Default)]
struct NoticeLevelPathVisitor(bool);

impl<'ast> Visit<'ast> for NoticeLevelPathVisitor {
    fn visit_expr_path(&mut self, expression: &'ast syn::ExprPath) {
        let segments = &expression.path.segments;
        if segments
            .iter()
            .rev()
            .nth(1)
            .is_some_and(|segment| segment.ident == "NoticeLevel")
        {
            self.0 = true;
        }
        visit::visit_expr_path(self, expression);
    }
}

fn is_notice_level(expr: &Expr) -> bool {
    let mut visitor = NoticeLevelPathVisitor::default();
    visitor.visit_expr(expr);
    visitor.0
}

fn string_literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(literal) => match &literal.lit {
            syn::Lit::Str(value) => Some(value.value()),
            _ => None,
        },
        Expr::MethodCall(method) => string_literal(&method.receiver),
        Expr::Reference(reference) => string_literal(&reference.expr),
        Expr::Paren(paren) => string_literal(&paren.expr),
        Expr::Group(group) => string_literal(&group.expr),
        Expr::Call(call) => call.args.first().and_then(string_literal),
        _ => None,
    }
}

#[derive(Default)]
struct NoticeCodeVisitor {
    codes: Vec<String>,
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::ExternCrate(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::ForeignMod(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Macro(item) => &item.attrs,
        Item::Mod(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::TraitAlias(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(item) => &item.attrs,
        ImplItem::Fn(item) => &item.attrs,
        ImplItem::Type(item) => &item.attrs,
        ImplItem::Macro(item) => &item.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(item) => &item.attrs,
        TraitItem::Fn(item) => &item.attrs,
        TraitItem::Type(item) => &item.attrs,
        TraitItem::Macro(item) => &item.attrs,
        _ => &[],
    }
}

impl<'ast> Visit<'ast> for NoticeCodeVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        // Skip only the cfg(test) item; keep scanning the remainder of the file.
        if is_test_only(item_attrs(item)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if is_test_only(impl_item_attrs(item)) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        if is_test_only(trait_item_attrs(item)) {
            return;
        }
        visit::visit_trait_item(self, item);
    }

    fn visit_expr_struct(&mut self, expression: &'ast ExprStruct) {
        if path_ends_with(&expression.path, "CoreEvent", "Notice") {
            for field in &expression.fields {
                match &field.member {
                    Member::Named(name) if name == "code" => {
                        if let Some(code) = string_literal(&field.expr) {
                            self.codes.push(code);
                        }
                    }
                    _ => {}
                }
            }
        }
        visit::visit_expr_struct(self, expression);
    }

    fn visit_expr_call(&mut self, expression: &'ast ExprCall) {
        let named_notice_constructor = match expression.func.as_ref() {
            Expr::Path(path) => path
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "notice"),
            _ => false,
        };
        let explicit_notice_level = expression.args.first().is_some_and(is_notice_level);
        if (named_notice_constructor || explicit_notice_level)
            && let Some(code) = expression.args.get(1).and_then(string_literal)
        {
            self.codes.push(code);
        }
        visit::visit_expr_call(self, expression);
    }

    fn visit_expr_tuple(&mut self, expression: &'ast ExprTuple) {
        if expression.elems.len() >= 2
            && is_notice_level(&expression.elems[0])
            && let Some(code) = string_literal(&expression.elems[1])
        {
            self.codes.push(code);
        }
        visit::visit_expr_tuple(self, expression);
    }

    fn visit_expr_macro(&mut self, expression: &'ast syn::ExprMacro) {
        if expression.mac.path.is_ident("vec") {
            let parser = Punctuated::<Expr, syn::Token![,]>::parse_terminated;
            if let Ok(items) = parser.parse2(expression.mac.tokens.clone()) {
                let mut nested = NoticeCodeVisitor::default();
                for item in &items {
                    nested.visit_expr(item);
                }
                self.codes.extend(nested.codes);
            }
        }
        visit::visit_expr_macro(self, expression);
    }
}

/// Collect literal Notice codes from Rust syntax, ignoring test-only items.
fn codes_in(source: &str) -> Vec<String> {
    let file = syn::parse_file(source).expect("Rust source used for Notice scanning must parse");
    let mut visitor = NoticeCodeVisitor::default();
    visitor.visit_file(&file);
    visitor.codes
}

#[cfg(test)]
mod scanner_tests {
    use super::codes_in;

    #[test]
    fn scans_production_items_after_test_modules_without_false_positives() {
        let source = r#"
            struct Other { code: String }
            struct Issue { level: NoticeLevel, code: String }

            fn before_tests() {
                let issue = Issue {
                    level: NoticeLevel::Warning,
                    code: "statusIssueOnly".into(),
                };
                let event = CoreEvent::Notice {
                    level: NoticeLevel::Warning,
                    code: "actualNotice".into(),
                    message: "message".into(),
                };
                let positional = make_notice(NoticeLevel::Info, "positionalNotice");
                let conditional_positional = make_notice(
                    if enabled {
                        NoticeLevel::Info
                    } else {
                        NoticeLevel::Warning
                    },
                    "conditionalPositionalNotice",
                );
                fn wrapped_notice(level: NoticeLevel) {
                    notice(level, "noticeWithDynamicLevel", "message");
                }
                let nested_level = CoreEvent::Notice {
                    level: if enabled {
                        NoticeLevel::Info
                    } else {
                        NoticeLevel::Warning
                    },
                    code: "nestedLevelNotice".into(),
                    message: "message".into(),
                };
                let tuple_notice = Some((
                    NoticeLevel::Error,
                    "tupleNotice",
                    "message",
                ));
                let vector_notices = vec![
                    CoreEvent::Notice {
                        level: NoticeLevel::Warning,
                        code: "noticeInsideVecMacro".into(),
                        message: "message".into(),
                    },
                    notice(NoticeLevel::Info, "helperInsideVecMacro", "message"),
                ];
                // CoreEvent::Notice { code: "commentOnly" }
                let text = "CoreEvent::Notice { code: \"stringOnly\" }";
            }

            #[cfg(test)]
            mod tests {
                #[test]
                fn test_only_notice() {
                    let _event = CoreEvent::Notice {
                        level: NoticeLevel::Info,
                        code: "testOnlyNotice".into(),
                        message: "test".into(),
                    };
                }
            }

            fn production_after_tests() {
                let _event = CoreEvent::Notice {
                    level: NoticeLevel::Error,
                    code: "afterTestModule".into(),
                    message: "message".into(),
                };
            }
        "#;
        assert_eq!(
            codes_in(source),
            [
                "actualNotice",
                "positionalNotice",
                "conditionalPositionalNotice",
                "noticeWithDynamicLevel",
                "nestedLevelNotice",
                "tupleNotice",
                "noticeInsideVecMacro",
                "helperInsideVecMacro",
                "afterTestModule"
            ]
        );
    }
}

/// コアが出す全ての Notice コード（重複なし・並べ替え済み）。
fn all_codes(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("apps/desktop/src-tauri/src"), &mut files);
    let mut codes: Vec<String> = files
        .iter()
        .filter(|path| path.components().any(|c| c.as_os_str() == "src"))
        .flat_map(|path| codes_in(&std::fs::read_to_string(path).unwrap()))
        .collect();
    codes.sort();
    codes.dedup();
    codes
}

#[test]
fn every_notice_code_has_a_ui_title() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let codes = all_codes(&root);
    assert!(codes.len() > 40, "見つかったコード: {codes:?}");
    let labels =
        std::fs::read_to_string(root.join("apps/desktop/src/app/noticeLabels.ts")).unwrap();
    let missing: Vec<&String> = codes
        .iter()
        .filter(|code| !labels.contains(&format!("  {code}: ")))
        .collect();
    assert!(
        missing.is_empty(),
        "見出しの無い Notice コード: {missing:?}"
    );
}

/// 画面の試験（`noticeIpc.test.tsx`）が読む IPC の実データ。
const FIXTURE: &str = "apps/desktop/src/app/fixtures/noticeIpc.json";

/// CODE-17: コアの Notice を IPC（Tauri の Channel は serde の JSON をそのまま渡す）で
/// 送る形に直した実データを、画面の試験の入力として固定する。全てのコードと、境界の例
/// （未知のコード・空の本文・HTML を含む本文・同じ知らせの重複・順序）を含む。
/// コードが増える・形が変わると一致しなくなる（`UPDATE_IPC_FIXTURES=1` で書き直す）。
#[test]
fn notice_ipc_fixture_matches_the_core_serialization() {
    use contract::{CoreEvent, NoticeLevel};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let notice = |level, code: &str, message: &str| {
        serde_json::to_value(CoreEvent::Notice {
            level,
            code: code.into(),
            message: message.into(),
        })
        .unwrap()
    };
    let levels = [NoticeLevel::Info, NoticeLevel::Warning, NoticeLevel::Error];
    let mut known: Vec<serde_json::Value> = Vec::new();
    for (i, code) in all_codes(&root).iter().enumerate() {
        known.push(notice(levels[i % 3], code, &format!("{code} の詳細")));
    }
    let edge = vec![
        notice(NoticeLevel::Warning, "futureNoticeV2", "新しい版の知らせ"),
        notice(NoticeLevel::Info, "constructor", "継承した名前のコード"),
        notice(NoticeLevel::Info, "saved", ""),
        notice(
            NoticeLevel::Error,
            "saveFailed",
            "<img src=x onerror=alert(1)> を保存できません",
        ),
        notice(NoticeLevel::Info, "saved", "保存しました。"),
        notice(NoticeLevel::Info, "saved", "保存しました。"),
        notice(NoticeLevel::Warning, "backupFailed", "1 件目"),
        notice(NoticeLevel::Warning, "backupFailed", "2 件目"),
    ];
    for value in known.iter().chain(&edge) {
        // IPC で渡るのは種別・水準・コード・本文の 4 つだけ（音声・文字起こし本文などの
        // 大きな・秘密のデータを載せる場所が無い）。
        let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["code", "level", "message", "type"]);
    }
    let body = serde_json::to_string_pretty(&serde_json::json!({ "known": known, "edge": edge }))
        .unwrap()
        + "\n";
    let path = root.join(FIXTURE);
    if std::env::var_os("UPDATE_IPC_FIXTURES").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &body).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        committed.replace("\r\n", "\n"),
        body,
        "{FIXTURE} がコアの Notice と合いません。生成コード一覧: {:?}。UPDATE_IPC_FIXTURES=1 で書き直す前に差分を確認してください",
        all_codes(&root),
    );
}
