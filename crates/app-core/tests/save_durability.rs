

#[test]
fn rename_success_with_unconfirmed_directory_sync_updates_project_state_and_warns() {
    let dir = dir("directory-sync-warning");
    let mut core = recognized(&dir);
    let target = dir.join("warning.vdoc");
    let (request, _) = core.begin_save(target.to_str()).unwrap();
    let mut outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
    outcome.durability = vdoc::SaveDurability::Unconfirmed("injected directory sync failure".into());

    let events = core.save_finished_with(Ok(outcome), None);
    assert_eq!(core.project_state().path(), Some(target.as_path()));
    assert_eq!(core.status().save.state, SaveState::Saved);
    assert!(target.is_file());
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::Notice {
            level: contract::NoticeLevel::Warning,
            code,
            message,
        } if code == "saved" && message.contains("永続化を確認できませんでした")
    )));
    // The state has advanced to the replacement file, so a subsequent save is not
    // rejected against the old pre-rename stamp.
    core.execute(&insert(&core, "次"));
    assert_eq!(notice(&save_now(&mut core, None)), Some("saved"));
    let _ = std::fs::remove_dir_all(&dir);
}
