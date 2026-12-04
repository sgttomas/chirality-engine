//! One command per engine method, each named `engine:<method>`.

use std::path::PathBuf;

use chirality_engine::{Answer, Harness, HarnessOption, HarnessSettings, Message, Project, ProjectId, RequestId, Result, Snapshot, ThreadId, ThreadView, TurnId, TurnSettings, Workflow, WorkflowDocument, WorkflowId};
use tauri::ipc::Invoke;
use tauri::{Runtime, State};

use crate::{Started, started};

pub(crate) fn handle<R: Runtime>(invoke: Invoke<R>) -> bool {
    let handler: fn(Invoke<R>) -> bool = tauri::generate_handler![
        snapshot,
        sign_in,
        cancel_sign_in,
        sign_out,
        add_project,
        remove_project,
        workflows,
        read_workflow,
        read_thread,
        start_thread,
        harness_options,
        start_harness_thread,
        send_harness,
        send,
        interrupt,
        fork,
        revert,
        rename,
        archive,
        mark_read,
        answer,
        read_file,
        check_harness_updates,
        install_harness,
        update_harness,
        cancel_harness_install,
        rollback_harness,
        apply_harness_update,
    ];
    handler(invoke)
}

type S<'a> = State<'a, Started>;

#[tauri::command(rename = "engine:snapshot")]
async fn snapshot(s: S<'_>) -> Result<Snapshot> {
    Ok(started(&s).await?.snapshot())
}
#[tauri::command(rename = "engine:sign_in")]
async fn sign_in(s: S<'_>) -> Result<()> {
    started(&s).await?.sign_in().await
}
#[tauri::command(rename = "engine:cancel_sign_in")]
async fn cancel_sign_in(s: S<'_>) -> Result<()> {
    started(&s).await?.cancel_sign_in().await
}
#[tauri::command(rename = "engine:sign_out")]
async fn sign_out(s: S<'_>) -> Result<()> {
    started(&s).await?.sign_out().await
}
#[tauri::command(rename = "engine:add_project")]
async fn add_project(s: S<'_>, path: PathBuf) -> Result<Project> {
    started(&s).await?.add_project(path).await
}
#[tauri::command(rename = "engine:remove_project")]
async fn remove_project(s: S<'_>, project: ProjectId) -> Result<()> {
    started(&s).await?.remove_project(&project).await
}
#[tauri::command(rename = "engine:workflows")]
async fn workflows(s: S<'_>, project: ProjectId) -> Result<Vec<Workflow>> {
    started(&s).await?.workflows(&project).await
}
#[tauri::command(rename = "engine:read_workflow")]
async fn read_workflow(s: S<'_>, project: ProjectId, workflow: WorkflowId) -> Result<WorkflowDocument> {
    started(&s).await?.read_workflow(&project, &workflow).await
}
#[tauri::command(rename = "engine:read_thread")]
async fn read_thread(s: S<'_>, thread: ThreadId) -> Result<ThreadView> {
    started(&s).await?.read_thread(&thread).await
}
#[tauri::command(rename = "engine:start_thread")]
async fn start_thread(s: S<'_>, project: ProjectId, message: Message, settings: TurnSettings) -> Result<ThreadId> {
    started(&s).await?.start_thread(&project, message, settings).await
}
#[tauri::command(rename = "engine:harness_options")]
async fn harness_options(s: S<'_>, project: ProjectId, harness: Harness, thread: Option<ThreadId>, settings: Option<HarnessSettings>) -> Result<Vec<HarnessOption>> {
    started(&s).await?.harness_options(&project, harness, thread.as_ref(), settings).await
}
#[tauri::command(rename = "engine:start_harness_thread")]
async fn start_harness_thread(s: S<'_>, project: ProjectId, harness: Harness, message: Message, settings: HarnessSettings) -> Result<ThreadId> {
    started(&s).await?.start_harness_thread(&project, harness, message, settings).await
}
#[tauri::command(rename = "engine:send_harness")]
async fn send_harness(s: S<'_>, thread: ThreadId, message: Message, settings: HarnessSettings) -> Result<()> {
    started(&s).await?.send_harness(&thread, message, settings).await
}
#[tauri::command(rename = "engine:send")]
async fn send(s: S<'_>, thread: ThreadId, message: Message, settings: TurnSettings) -> Result<()> {
    started(&s).await?.send(&thread, message, settings).await
}
#[tauri::command(rename = "engine:interrupt")]
async fn interrupt(s: S<'_>, thread: ThreadId) -> Result<()> {
    started(&s).await?.interrupt(&thread).await
}
#[tauri::command(rename = "engine:fork")]
async fn fork(s: S<'_>, thread: ThreadId, through: TurnId) -> Result<ThreadId> {
    started(&s).await?.fork(&thread, &through).await
}
#[tauri::command(rename = "engine:revert")]
async fn revert(s: S<'_>, thread: ThreadId, from: TurnId) -> Result<()> {
    started(&s).await?.revert(&thread, &from).await
}
#[tauri::command(rename = "engine:rename")]
async fn rename(s: S<'_>, thread: ThreadId, title: String) -> Result<()> {
    started(&s).await?.rename(&thread, title).await
}
#[tauri::command(rename = "engine:archive")]
async fn archive(s: S<'_>, thread: ThreadId) -> Result<()> {
    started(&s).await?.archive(&thread).await
}
#[tauri::command(rename = "engine:mark_read")]
async fn mark_read(s: S<'_>, thread: ThreadId) -> Result<()> {
    started(&s).await?.mark_read(&thread);
    Ok(())
}
#[tauri::command(rename = "engine:answer")]
async fn answer(s: S<'_>, request: RequestId, answer: Answer) -> Result<()> {
    started(&s).await?.answer(&request, answer).await
}
#[tauri::command(rename = "engine:read_file")]
async fn read_file(s: S<'_>, project: ProjectId, path: PathBuf) -> Result<String> {
    started(&s).await?.read_file(&project, path).await
}

#[tauri::command(rename = "engine:check_harness_updates")]
async fn check_harness_updates(s: S<'_>) -> Result<()> {
    started(&s).await?.check_harness_updates().await
}
#[tauri::command(rename = "engine:install_harness")]
async fn install_harness(s: S<'_>, harness: Harness) -> Result<()> {
    started(&s).await?.install_harness(harness).await
}
#[tauri::command(rename = "engine:update_harness")]
async fn update_harness(s: S<'_>, harness: Harness) -> Result<()> {
    started(&s).await?.update_harness(harness).await
}
#[tauri::command(rename = "engine:cancel_harness_install")]
async fn cancel_harness_install(s: S<'_>, harness: Harness) -> Result<()> {
    started(&s).await?.cancel_harness_install(harness).await
}
#[tauri::command(rename = "engine:rollback_harness")]
async fn rollback_harness(s: S<'_>, harness: Harness) -> Result<()> {
    started(&s).await?.rollback_harness(harness).await
}
#[tauri::command(rename = "engine:apply_harness_update")]
async fn apply_harness_update(s: S<'_>, harness: Harness) -> Result<()> {
    started(&s).await?.apply_harness_update(harness).await
}
