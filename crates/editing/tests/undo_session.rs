//! 9.1, 16.21.1, 16.22.1, 16.29 / AT-005: Undo/Redoと未確定編集。

use std::sync::Arc;

use domain::structure::{merge_segments, split_segment};
use domain::testing::{SequentialIdSource, aligned, chunk, doc, s, seg, sp, standard, texts};
use domain::{ErrorKind, TextPosition, TextRange, TranscriptDocument};
use editing::{DocumentChange, EditSession, UndoHistory, insert};

fn at(segment: u32, offset: usize) -> TextPosition {
    TextPosition::new(s(segment), offset)
}

/// 録音中に新しいFinalが届いた状況を模擬する（末尾にChunkとSegmentを追加）。
fn append_final(d: &TranscriptDocument, n: u32, text: &str) -> TranscriptDocument {
    let start = 100_000 + u64::from(n) * 1_000;
    let mut chunks = d.chunks().to_vec();
    chunks.push(chunk(100 + n, start, start + 1_000));
    let mut segments = d.segments().to_vec();
    segments.push(seg(n, start, start + 1_000, text, None));
    d.with_parts(chunks, segments, d.lineage().to_vec())
        .unwrap()
}

#[test]
fn 分割のundoはidと系譜と時刻を含めて復元しredoで再適用する() {
    let mut history = UndoHistory::new();
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![aligned(1, 0, 16_000, "abcd", Some(sp('a')))],
    );
    let split = split_segment(&d, at(1, 2), &mut SequentialIdSource::default())
        .unwrap()
        .document;
    history.record("発話分割", DocumentChange::compute(&d, &split));

    let undone = history.undo(&split).unwrap();
    let [restored] = undone.segments() else {
        panic!("発話は1つ")
    };
    assert!(Arc::ptr_eq(&d.segments()[0], restored));
    assert_eq!(undone.lineage().len(), 0);

    let redone = history.redo(&undone).unwrap();
    let ids = |x: &TranscriptDocument| x.segments().iter().map(|y| y.id()).collect::<Vec<_>>();
    assert_eq!(ids(&redone), ids(&split));
    assert_eq!(redone.lineage().len(), 1);
}

#[test]
fn undoは操作後に届いた範囲外のfinalを消さない() {
    let mut history = UndoHistory::new();
    let d = standard();
    let merged = merge_segments(&d, &[s(1), s(2)], &mut SequentialIdSource::default())
        .unwrap()
        .document;
    history.record("発話結合", DocumentChange::compute(&d, &merged));
    let with_final = append_final(&merged, 50, "新しい発話");
    let undone = history.undo(&with_final).unwrap();
    assert_eq!(texts(&undone), "こんにちは|今日は|晴れです|新しい発話");
}

#[test]
fn chunk結合のundoはchunkと系譜を戻す() {
    let mut history = UndoHistory::new();
    let d = standard();
    let merged = domain::structure::merge_chunks(
        &d,
        &[domain::testing::c(1), domain::testing::c(2)],
        &mut SequentialIdSource::default(),
    )
    .unwrap();
    history.record("チャンク結合", DocumentChange::compute(&d, &merged));
    let undone = history.undo(&merged).unwrap();
    assert_eq!(undone.chunks(), d.chunks());
    assert_eq!(undone.lineage().len(), 0);
}

#[test]
fn 対象が別の操作で変わっている場合のundoは適用せず履歴も維持する() {
    let mut history = UndoHistory::new();
    let d = standard();
    let edited = insert(&d, at(2, 0), "X").unwrap().document;
    history.record("編集", DocumentChange::compute(&d, &edited));
    // 同じSegmentが別経路（例: 再認識）で置き換わった
    let replaced = insert(&edited, at(2, 0), "Y").unwrap().document;
    assert_eq!(
        history.undo(&replaced).unwrap_err().kind,
        ErrorKind::StaleRevision
    );
    assert!(history.can_undo());
    assert!(!history.can_redo());
}

#[test]
fn 新しい操作はredoを破棄し空の変更は記録しない() {
    let mut history = UndoHistory::new();
    let d = standard();
    let a = insert(&d, at(1, 0), "A").unwrap().document;
    history.record("A", DocumentChange::compute(&d, &a));
    let undone = history.undo(&a).unwrap();
    assert!(history.can_redo());
    history.record("空", DocumentChange::compute(&undone, &undone));
    assert!(history.can_redo());
    let b = insert(&undone, at(1, 0), "B").unwrap().document;
    history.record("B", DocumentChange::compute(&undone, &b));
    assert!(!history.can_redo());
    assert_eq!(history.peek_undo().unwrap().label, "B");
    assert_eq!(history.redo(&b).unwrap_err().kind, ErrorKind::NothingToRedo);
}

#[test]
fn 未確定編集はenterで1つのundo単位として確定する() {
    let mut history = UndoHistory::new();
    let d = standard();
    let mut session = EditSession::begin(&d, at(2, 3));
    session.insert("も").unwrap();
    session.insert("快晴").unwrap();
    assert_eq!(d.segments()[1].text(), "今日は"); // 確定前は元文書に反映しない
    let (committed, change) = session.commit(&d).unwrap();
    history.record("本文編集", change);
    assert_eq!(texts(&committed), "こんにちは|今日はも快晴|晴れです");
    assert_eq!(
        texts(&history.undo(&committed).unwrap()),
        "こんにちは|今日は|晴れです"
    );
}

#[test]
fn escでは確定せず編集開始時点のまま() {
    let d = standard();
    let mut session = EditSession::begin(&d, at(1, 0));
    session.insert("XYZ").unwrap();
    // 破棄 = セッションを捨てて base を使い続ける
    assert!(Arc::ptr_eq(&session.base().segments()[0], &d.segments()[0]));
    assert_eq!(session.working().segments()[0].text(), "XYZこんにちは");
}

#[test]
fn 未確定編集中は対象外segmentへキャレットを移動できない() {
    let d = standard();
    let mut session = EditSession::begin(&d, at(1, 0));
    assert!(session.can_move_caret_to(at(3, 0))); // 変更前は移動可
    session.insert("X").unwrap();
    assert!(session.can_move_caret_to(at(1, 3)));
    assert_eq!(
        session.move_caret(at(3, 0)).unwrap_err().kind,
        ErrorKind::PendingEdit
    );
    assert_eq!(session.caret(), Some(at(1, 1)));
}

#[test]
fn 未確定編集中は対象外segmentの編集を拒否する() {
    let d = standard();
    let mut session = EditSession::begin(&d, at(1, 0));
    session.insert("X").unwrap();
    let error = session
        .delete(TextRange::new(at(3, 0), at(3, 1)))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::PendingEdit);
    assert_eq!(session.working().segments()[2].text(), "晴れです");
}

#[test]
fn at005_編集中に届いたfinalは確定時も保持され編集もasrで上書きされない() {
    let d = standard();
    let mut session = EditSession::begin(&d, at(3, 4));
    session.insert("ね").unwrap();
    let current = append_final(&d, 50, "続きの発話");
    let (committed, _) = session.commit(&current).unwrap();
    assert_eq!(texts(&committed), "こんにちは|今日は|晴れですね|続きの発話");
}

#[test]
fn 範囲選択の削除で複数segmentにまたがる未確定編集も1単位で確定する() {
    let mut history = UndoHistory::new();
    let d = standard();
    let mut session = EditSession::begin(&d, at(1, 3));
    session
        .replace(TextRange::new(at(1, 3), at(2, 2)), "、明日")
        .unwrap();
    assert!(session.can_move_caret_to(at(2, 0)));
    let (committed, change) = session.commit(&d).unwrap();
    history.record("本文編集", change);
    assert_eq!(texts(&committed), "こんに、明日|は|晴れです");
    assert_eq!(texts(&history.undo(&committed).unwrap()), texts(&d));
}

/// PERF-003: 保持している scope は、毎回 base→working の差分を取った結果と常に同じ。
fn assert_scope_matches(session: &EditSession) {
    let expected: std::collections::HashSet<_> = if session.has_changes() {
        DocumentChange::compute(session.base(), session.working())
            .segments_after()
            .collect()
    } else {
        std::collections::HashSet::new()
    };
    assert_eq!(session.scope(), &expected);
}

#[test]
fn perf003_scopeは各操作の後も差分の再計算と一致する() {
    let d = standard();
    let mut session = EditSession::begin(&d, at(1, 0));
    assert_scope_matches(&session);
    assert!(session.scope().is_empty());
    // キャレット移動だけでは変わらない
    session.move_caret(at(2, 1)).unwrap();
    assert_scope_matches(&session);
    session.insert("X").unwrap();
    assert_scope_matches(&session);
    assert_eq!(session.scope().len(), 1);
    session.insert("YZ").unwrap();
    assert_scope_matches(&session);
    // 同じSegmentの中の削除・置換
    session.delete(TextRange::new(at(2, 0), at(2, 1))).unwrap();
    assert_scope_matches(&session);
    session
        .replace(TextRange::new(at(2, 0), at(2, 2)), "今")
        .unwrap();
    assert_scope_matches(&session);
    // 拒否された操作では変わらない
    let before = session.scope().clone();
    assert!(session.delete(TextRange::new(at(3, 0), at(3, 1))).is_err());
    assert_eq!(session.scope(), &before);
    assert_scope_matches(&session);
    // 何も変えない操作（空の削除）でも変わらない
    session.delete(TextRange::new(at(2, 0), at(2, 0))).ok();
    assert_scope_matches(&session);
    // 確定しても保持している scope は作業用文書のまま
    let (committed, _) = session.commit(&d).unwrap();
    assert_ne!(texts(&committed), texts(&d));
    assert_scope_matches(&session);
}

#[test]
fn perf003_segmentをまたぐ置換ではscopeが結合後のsegmentになる() {
    let d = standard();
    let mut session = EditSession::begin(&d, at(1, 3));
    session
        .replace(TextRange::new(at(1, 3), at(2, 2)), "、明日")
        .unwrap();
    assert_scope_matches(&session);
    let id = session.working().segments()[0].id();
    assert!(session.scope().contains(&id));
    assert!(session.can_move_caret_to(TextPosition::new(id, 0)));
}

#[test]
fn 後から届いた中身は_作った操作と1回で戻せる() {
    let d = doc(
        vec![chunk(1, 0, 8000)],
        vec![
            aligned(1, 0, 4000, "あいうえ", None),
            aligned(2, 4000, 8000, "かきくけ", None),
        ],
    );
    let mut ids = SequentialIdSource::default();
    let mut history = UndoHistory::new();
    let split = split_segment(&d, at(1, 2), &mut ids).unwrap().document;
    history.record("改段落", DocumentChange::compute(&d, &split));
    // 別の発話を編集した後に、左側の結果が届く。
    let edited = domain::structure::set_reviewed(&split, &[s(2)], true).unwrap();
    history.record("確認", DocumentChange::compute(&split, &edited));
    let position = history.position();
    let old = Arc::clone(&edited.segments()[0]);
    let new = Arc::new(old.with_chars(old.chars()[..1].to_vec()).unwrap());
    let mut segments = edited.segments().to_vec();
    segments[0] = Arc::clone(&new);
    let refined = edited.with_segments(segments).unwrap();
    assert!(history.amend_segment(&old, &new));
    assert_ne!(history.position(), position);

    let once = history.undo(&refined).unwrap();
    let back = history.undo(&once).unwrap();
    assert_eq!(back.segments(), d.segments());
    let again = history.redo(&back).unwrap();
    assert!(Arc::ptr_eq(&again.segments()[0], &new));
    // 戻した単位が、その発話に触れていれば差し替えない。
    history.undo(&again).unwrap();
    assert!(!history.amend_segment(&new, &old));
}

#[test]
fn まとめて差し替えられなければ_どの単位も変えない() {
    let d = doc(
        vec![chunk(1, 0, 8000)],
        vec![
            aligned(1, 0, 4000, "あいうえ", None),
            aligned(2, 4000, 8000, "かきくけ", None),
        ],
    );
    let mut ids = SequentialIdSource::default();
    let mut history = UndoHistory::new();
    let split = split_segment(&d, at(1, 2), &mut ids).unwrap().document;
    history.record("改段落", DocumentChange::compute(&d, &split));
    // 2つ目の発話を作った単位は無いので、まとめては差し替えられない。
    let shorter = |i: usize| {
        let old = Arc::clone(&split.segments()[i]);
        let new = Arc::new(old.with_chars(old.chars()[..1].to_vec()).unwrap());
        (old, new)
    };
    let last = split.segments().len() - 1;
    let replaced = [shorter(0), shorter(last)];
    assert!(!history.amend_segments(&replaced));
    // 別の単位として記録し、2回で元へ戻せる。
    let mut segments = split.segments().to_vec();
    segments[0] = Arc::clone(&replaced[0].1);
    segments[last] = Arc::clone(&replaced[1].1);
    let refined = split.with_segments(segments).unwrap();
    let change = DocumentChange::compute(&split, &refined);
    history.record_result("再認識", change, (), &replaced);
    let once = history.undo(&refined).unwrap();
    assert_eq!(once.segments(), split.segments());
    assert_eq!(history.undo(&once).unwrap().segments(), d.segments());

    let both = [shorter(0), shorter(1)];
    let mut history = UndoHistory::<()>::new();
    history.record("改段落", DocumentChange::compute(&d, &split));
    assert!(history.amend_segments(&both));
}
