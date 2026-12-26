use super::*;

#[test]
fn jobs_follow_the_initiating_module() {
    let mut j = json!({"input":{"kind":"image"}});
    assert_eq!(job_page(&j), CreationPage::Images);
    let mut panel = CreationPanel::new(Default::default());
    panel.page = CreationPage::Nodes;
    panel.data = json!({"project":{"jobs":[{"nodeId":"a"},{"nodeId":"b"}]}});
    panel.selected = "a".into();
    assert_eq!(panel.module_jobs().collect::<Vec<_>>(), vec![&json!({"nodeId":"a"})]);
    j["nodeId"] = json!("deleted");
    assert_eq!(job_page(&j), CreationPage::Nodes);
    j["input"]["kind"] = json!("video");
    assert_eq!(job_page(&j), CreationPage::Nodes);
    assert_eq!(job_page(&json!({"input":{"kind":"audio"}})), CreationPage::Video);
}

#[test]
fn history_search_matches_renames_and_keeps_the_saved_name_after_removal() {
    let job = json!({"id":"abc","clipName":"雨夜","input":{"sequenceId":"s","trackId":"c","prompt":"车站","model":"Seedance"},
        "remote":{"runId":"RUN-123"}});
    let project = json!({"sequences":[{"id":"s","name":"序章","tracks":[{"id":"lane","generations":[{"id":"c","name":"夜行"}]}]}]});
    let title = job_clip_title(&project, &job);
    assert!(history_matches(&job, &title, "序章 夜行 雨夜 车站 seed run-123"));
    assert!(!history_matches(&job, &title, "海边"));
    assert_eq!(job_clip_title(&Value::Null, &job), "雨夜");
}

#[test]
fn cli_details_require_submission_ids_and_keep_drafts_separate() {
    let mut job = json!({"status":"draft","input":{"provider":"jimeng-novel","prompt":"镜头 1\n雨夜"}});
    assert_eq!(prompt_title(&job), "待提交的提示词");
    job["status"] = json!("done");
    assert!(!jimeng_submitted(&job));
    job["remote"] = json!({"threadId":"th","runId":"r"});
    assert_eq!(prompt_title(&job), "实际提交的提示词 · --prompt");
    job["input"]["prompt"] = json!("");
    assert_eq!(prompt_title(&job), "即梦 CLI · 未传 --prompt");
}

#[test]
fn historical_references_keep_original_metadata_after_relink() {
    let id = json!("portrait");
    let job = json!({"status":"done", "references":[{"id":"portrait", "path":"old.png", "updatedAt":1}]});
    let mut current = json!({"id":"portrait", "path":"new.png", "thumbnail":"new-thumb.png", "updatedAt":2});
    let original = original_reference(&job, 0, &id, Some(&current)).unwrap();
    assert_eq!(original["path"], "old.png");
    assert_eq!(reference_thumbnail(original, Some(&current), false), None);
    current["path"] = json!("old.png");
    assert_eq!(reference_thumbnail(&job["references"][0], Some(&current), false), None);
    assert_eq!(original_reference(&json!({"status":"done"}), 0, &id, Some(&current)), None);
    assert_eq!(original_reference(&json!({"status":"draft","remote":{"draftVersion":"1"}}), 0, &id, Some(&current)), None);
}

#[test]
fn only_the_current_service_and_step_can_be_confirmed() {
    let mut job = json!({"status":"draft", "input":{"kind":"video","provider":"dreamina"}});
    assert_eq!(stage(&job), "legacy");
    for &(provider, _) in providers::VISUAL {
        job["input"]["provider"] = json!(provider);
        job["status"] = json!("draft");
        job["remote"] = Value::Null;
        assert_eq!(stage(&job), provider);
        job["status"] = json!("submitted");
        assert_eq!(stage(&job), "query");
        job["remote"]["ready"] = json!("true");
        assert_eq!(stage(&job), "retrieve");
        job["status"] = json!("unknown");
        assert_eq!(stage(&job), "query");
    }
}
