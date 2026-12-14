import { useEffect, useState, type ReactNode } from "react";

import type { ThreadView, Workflow, WorkflowId } from "../engine/types";
import { changesOf, shortPath, type Change } from "../state/selectors";
import { describe, useProjectRoot, useStore, useStoreHandle } from "../state/store";
import { Markdown } from "./conversation/Markdown";
import { Diff, FileStats, PatchPath } from "./Diff";
import { Icon } from "./Icon";
import { usePanel, type PanelTab } from "./panel";
import { shownWorkflow, WorkflowTab } from "./WorkflowTab";
import "./styles/panel.css";

/** What a side panel tab is given: the selected thread, if it has been read, its workflows, its
 * changes, and the file and workflow chosen in the panel. */
export interface PanelView {
  view: ThreadView | undefined;
  workflows: Workflow[] | undefined;
  changes: Change[];
  file: string | null;
  /** The workflow opened to read, if any. */
  workflow?: WorkflowId | null;
  /** Counts each time a workflow is opened to read (see `Panel.workflowRead`). */
  workflowRead?: number;
}

export interface PanelTabSpec {
  tab: PanelTab;
  label: string;
  /** A number shown beside the label, if any. */
  count?(panel: PanelView): number;
  render(panel: PanelView): ReactNode;
}

const pathsOf = (changes: Change[]) => [...new Set(changes.map((c) => c.path))];
function destination(change: Change) {
  if (change.operation?.kind === "delete") return null;
  return change.operation?.kind === "update" ? change.operation.moveTo ?? change.path : change.path;
}

function previewFiles(changes: Change[]) {
  const files = new Set<string>();
  for (const change of changes) {
    const target = destination(change);
    if (target !== change.path) files.delete(change.path);
    if (target) files.add(target);
  }
  return files;
}

function previewPath(changes: Change[], paths: string[], file: string | null) {
  if (!file) return paths.at(-1);
  if (paths.includes(file)) return file;
  let current: string | null = file;
  for (const change of changes) {
    if (change.path === current) current = destination(change);
  }
  return current === file ? paths.at(-1) : current;
}

const selectedChange = ({ changes, file }: PanelView) => changes.some((c) => c.path === file) ? file : null;

/** Reported changes, workflow instructions and a preview of a file in the current thread's changes. */
export const standardTabs: PanelTabSpec[] = [
  { tab: "changes", label: "Changes", count: (p) => pathsOf(p.changes).length, render: (p) => <Changes changes={p.changes} file={selectedChange(p)} /> },
  { tab: "workflow", label: "Workflow", render: (p) => <WorkflowTab workflow={shownWorkflow(p.view, p.workflows, p.workflow ?? null)} readSeq={p.workflowRead} /> },
  { tab: "preview", label: "Preview", render: (p) => <Preview key={p.view?.summary.id} changes={p.changes} file={p.file} /> },
];

/** The side panel, inside a `PanelContext`: the standard tabs, or the ones given. */
export function RightPanel({ tabs = standardTabs }: { tabs?: PanelTabSpec[] }) {
  const control = usePanel();
  const view = useStore((s) => (s.thread ? s.model!.views[s.thread] : undefined));
  const workflows = useStore((s) => (s.project ? s.workflows[s.project] : undefined));
  const inView = useStore((s) => s.thread ?? s.project);
  if (!control) return null;
  const { panel, show, toggle } = control;
  // A workflow opened for another thread (or project) than the one in view is not shown.
  const workflow = panel.workflowScope === undefined || panel.workflowScope === inView ? (panel.workflow ?? null) : null;
  const shown: PanelView = { view, workflows, changes: changesOf(view), file: panel.file, workflow, workflowRead: workflow ? panel.workflowRead : undefined };
  const current = tabs.find((t) => t.tab === panel.tab) ?? tabs[0];
  return (
    <aside className="panel" aria-label="Side panel">
      <div className="panel-tabs" role="tablist">
        {tabs.map((t) => {
          const count = t.count?.(shown) ?? 0;
          return (
            <button key={t.tab} role="tab" aria-selected={current?.tab === t.tab} className="panel-tab" onClick={() => show(t.tab, panel.file)}>
              {t.label}
              {count > 0 && <span className="panel-count">{count}</span>}
            </button>
          );
        })}
        <span className="panel-spacer" />
        <button className="quiet" aria-label="Close side panel" onClick={toggle}>
          <Icon name="x" />
        </button>
      </div>
      <div className="panel-body">{current?.render(shown)}</div>
    </aside>
  );
}

function Changes({ changes, file }: { changes: Change[]; file: string | null }) {
  const show = usePanel()!.show;
  const root = useProjectRoot();
  if (changes.length === 0) return <p className="panel-empty">No changes yet</p>;
  const previews = previewFiles(changes);
  const shown = file ? changes.filter((c) => c.path === file) : changes;
  return (
    <div className="panel-changes">
      <ul className="panel-files">
        {pathsOf(changes).map((path) => (
          <li key={path}>
            <button aria-current={path === file ? "true" : undefined} className="panel-file" onClick={() => show("changes", path === file ? null : path)}>
              <span className="panel-file-name">{path.split("/").pop()}</span>
              <span className="panel-file-dir">{shortPath(path, root).split("/").slice(0, -1).join("/")}</span>
              <FileStats files={changes.filter((c) => c.path === path)} />
            </button>
          </li>
        ))}
      </ul>
      {shown.map((c, i) => {
        const target = destination(c);
        return (
          <section key={`${c.turn}-${c.path}-${i}`} className="panel-diff">
            <header className="panel-diff-head">
              <span className="mono"><PatchPath file={c} root={root} /></span>
              {target && previews.has(target) && (
                <button className="quiet" onClick={() => show("preview", target)}>
                  Preview
                </button>
              )}
            </header>
            <Diff diff={c.diff} operation={c.operation ?? null} />
          </section>
        );
      })}
    </div>
  );
}

/** A fresh read of the file in the project. */
function Preview({ changes, file }: { changes: Change[]; file: string | null }) {
  const store = useStoreHandle();
  const show = usePanel()!.show;
  const root = useProjectRoot();
  const project = useStore((s) => s.project);
  const paths = [...previewFiles(changes)];
  const path = previewPath(changes, paths, file);
  const versions = changes.filter((change) => destination(change) === path);
  const latest = versions.at(-1);
  const [content, setContent] = useState<{ path: string; text: string } | { path: string; error: string } | null>(null);

  useEffect(() => {
    if (!path || !project) return;
    let current = true;
    setContent(null);
    store.engine.readFile(project, path).then(
      (text) => current && setContent({ path, text }),
      (e) => current && setContent({ path, error: describe(e) }),
    );
    return () => {
      current = false;
    };
  }, [store, project, path, versions.length, latest?.turn, latest?.diff]);

  if (!paths.length) return <p className="panel-empty">No file to preview</p>;
  const shown = content?.path === path ? content : null;
  return (
    <div className="panel-preview">
      {(paths.length > 1 || !path) && (
        <div className="panel-preview-pick">
          {paths.map((p) => (
            <button key={p} className={`quiet ${p === path ? "is-on" : ""}`} onClick={() => show("preview", p)}>
              {p.split("/").pop()}
            </button>
          ))}
        </div>
      )}
      {path && <div className="mono faint panel-preview-path">{shortPath(path, root)}</div>}
      {shown && "error" in shown && <p className="panel-empty">{shown.error}</p>}
      {shown && "text" in shown && (/\.(md|markdown)$/i.test(shown.path) ? <Markdown text={shown.text} /> : <pre className="panel-preview-text">{shown.text}</pre>)}
    </div>
  );
}
