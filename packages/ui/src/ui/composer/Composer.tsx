import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import type { Attachment, Harness, ThreadSummary, TurnSettings, Workflow } from "../../engine/types";
import { accountOf, defaultHarness, harnessNames, harnessState, installProblem, isLive, modelsOf, readyHarnesses, rememberHarness, runtimeProblem, supports } from "../../state/harness";
import { draftKey, emptyDraft, type Draft } from "../../state/drafts";
import { isRunning, nameOf, pendingFor, shortPath } from "../../state/selectors";
import { remember, remembered, resolveSettings } from "../../state/settings";
import { useProjectRoot, useOpenThread, useStore, useScopedConversation, useStoreHandle } from "../../state/store";
import { SignIn } from "../FirstUse";
import { SubagentControls } from "../Subagents";
import { Icon } from "../Icon";
import { useWorkflowReader } from "../panel";
import { Approval } from "./Approval";
import { Dropdown } from "./Dropdown";
import { HarnessControls, useHarnessOptions } from "./HarnessControls";
import { Controls } from "./Controls";
import { mentionFrom, mentionGroups, MentionMenu, typedMention, type Mention } from "./Mentions";
import { Question } from "./Question";
import { WorkflowPicker } from "./WorkflowPicker";
import "../styles/base.css";
import "../styles/composer.css";

const imageExt = /\.(png|jpe?g|gif|webp|heic|tiff?)$/i;

/** The message box for the selected thread, or for a new thread in the selected project:
 * attachments, threads mentioned with `@`, the workflow picker, model, reasoning and access, and the
 * approval or question waiting on the person. */
export function Composer() {
  const key = useStore((s) => s.thread ?? s.project);
  const subagent = useStore((s) => !!s.model!.snapshot.threads.find((t) => t.id === s.thread)?.subagent);
  if (!key) return null;
  return subagent ? <SubagentControls key={key} /> : <HarnessComposer key={key} />;
}

function HarnessComposer() {
  const thread = useStore((s) => s.thread);
  const snapshot = useStore((s) => s.model!.snapshot);
  const summary = snapshot.threads.find((t) => t.id === thread);
  const [chosen, setChosen] = useState<Harness | null>(null);
  const harness = thread ? summary?.harness : (chosen ?? defaultHarness(snapshot));
  if (!harness) return null;
  // A new thread offers the harnesses that are ready; a thread keeps its own whatever its state.
  const options: Harness[] = readyHarnesses(snapshot);
  const selectHarness = (next: Harness) => {
    rememberHarness(next);
    setChosen(next);
  };

  let picker: ReactNode = null;
  if (!thread && options.length > 1) {
    picker = <Dropdown
      title="Harness"
      value={harness}
      label={harnessNames[harness]}
      options={options.map((h) => ({ value: h, label: harnessNames[h] }))}
      onPick={selectHarness}
    />;
  } else if (thread) {
    picker = <span className="harness-name">{harnessNames[harness]}</span>;
  }
  return <ThreadComposer key={harness} harness={harness} picker={picker} />;
}

function ThreadComposer({ harness, picker }: { harness: Harness; picker: ReactNode }) {
  const store = useStoreHandle();
  const openThread = useOpenThread();
  const thread = useStore((s) => s.thread);
  const project = useStore((s) => s.project)!;
  const models = useStore((s) => modelsOf(s.model!.snapshot, harness));
  const summary = useStore((s) => s.model!.snapshot.threads.find((t) => t.id === s.thread));
  const view = useStore((s) => (s.thread ? s.model!.views[s.thread] : undefined));
  const pending = useStore((s) => pendingFor(s.model!.snapshot, s.thread));
  const workflows = useStore((s) => s.workflows[project]) ?? [];
  const running = isRunning(view) || summary?.status.state === "working";
  const root = useProjectRoot();
  const read = useWorkflowReader();
  // The draft lives in the store, with its thread (or the project's new thread).
  const key = draftKey(thread, project);
  const { text, attachments, threads: mentioned, workflow, keep } = useStore((s) => s.drafts[key] ?? emptyDraft);
  const snapshot = useStore((s) => s.model!.snapshot);
  const edit = (change: Partial<Draft> | ((d: Draft) => Partial<Draft>)) => store.editDraft(key, change);

  // An installation that cannot run says why, in place of its controls, and its settings are not asked for.
  // A native runtime's failed start keeps the controls, whose Retry asks again; Codex's says why.
  // A thread on a Codex that runs keeps its controls whatever the installation says of a later start.
  const state = harnessState(snapshot, harness);
  const supplierMenu = state?.capabilities.settings.some((key) => key === "mode" || key === "permissionMode") ?? false;
  const live = !!thread && isLive(state) && (running || !supplierMenu);
  const unavailable = live ? null : installProblem(state);
  const checking = !live && state?.install.state === "checking";
  const nativeOptions = useHarnessOptions(project, thread, harness, supplierMenu && !running && !unavailable && !checking);
  const steer = supports(snapshot, harness, "steer");
  const canAttach = supports(snapshot, harness, "attach");
  const canMention = supports(snapshot, harness, "mention");
  const problem = unavailable ?? (supplierMenu ? null : runtimeProblem(state));
  const account = accountOf(snapshot, harness).state;
  const needsSignIn = supports(snapshot, harness, "signIn") && !problem && (account === "signedOut" || account === "signingIn");
  const [wanted, setSettings] = useState(() => summary?.settings ?? remembered());
  const settings = resolveSettings(models, wanted);
  const offersSend = supports(snapshot, harness, "send");
  const canSend = offersSend && !problem && !checking && !needsSignIn
    && (canAttach || !attachments.length) && (canMention || !mentioned.length)
    && (!supplierMenu || running || nativeOptions.menu.state === "ready");
  const queued = snapshot.queued?.filter((entry) => entry.thread === thread);
  const action = running ? (steer ? "Steer" : "Queue") : "Send";
  const ready = canSend && !!text.trim();
  // The mention being typed, kept in a ref too so a caret move heard before the next render sees it.
  const [mention, setMentionState] = useState<Mention | null>(null);
  const open = useRef<Mention | null>(null);
  const setMention = (next: Mention | null) => {
    open.current = next;
    setMentionState(next);
  };
  const [active, setActive] = useState(0);
  const input = useRef<HTMLTextAreaElement>(null);
  // Where the caret goes once the text it follows is in the box.
  const caret = useRef<number | null>(null);
  const groups = mention ? mentionGroups(snapshot, project, thread, mention.query) : [];
  const choices = groups.flatMap((g) => g.threads);
  const mentioning = choices.length > 0;
  /** The mention as typed, while some thread's title matches it: it closes for good when none does. */
  const matching = (m: Mention | null) => (m && mentionGroups(snapshot, project, thread, m.query).length > 0 ? m : null);

  useLayoutEffect(() => {
    const at = caret.current;
    if (at === null || !input.current) return;
    caret.current = null;
    input.current.focus();
    input.current.setSelectionRange(at, at);
  }, [text]);

  const scoped = useScopedConversation();
  useEffect(() => {
    if (!scoped && !pending) input.current?.focus();
  }, [pending, scoped]);

  const choose = (next: TurnSettings) => {
    setSettings(next);
    remember(next);
  };

  const select = (next: Workflow | null, keepIt: boolean) => edit({ workflow: next, keep: next !== null && keepIt });

  const send = () => {
    setMention(null);
    if (!ready) return;
    if (!supplierMenu) return store.sendDraft(key, project, thread, harness, settings, openThread);
    // A running session keeps its settings. Its menu is unavailable until the turn ends.
    if (running) return store.sendDraft(key, project, thread, harness, { access: "unknown", values: {} }, openThread);
    if (nativeOptions.menu.state !== "ready") return;
    const values = Object.fromEntries(nativeOptions.menu.options
      .filter((o) => o.choices.some((c) => c.id === o.current))
      .map((o) => [o.id, o.current]));
    return store.sendDraft(key, project, thread, harness, { access: "unknown", values }, openThread);
  };

  const stop = () => thread && store.attempt(() => store.engine.interrupt(thread));

  const attach = async () => {
    const paths = await store.host.pickFiles();
    const added = paths.map((path): Attachment => (imageExt.test(path) ? { kind: "image", path } : { kind: "file", path }));
    edit((d) => ({ attachments: [...d.attachments, ...added.filter((n) => !d.attachments.some((x) => x.path === n.path))] }));
  };

  const onChange = (value: string, at: number, deleted: boolean) => {
    // An open mention follows the typing; only an `@` typed fresh opens one.
    const now = !canMention ? null : open.current ? mentionFrom(value, open.current.start, at) : deleted ? null : typedMention(text, value, at);
    edit({ text: value });
    setMention(matching(now));
    setActive(0);
  };

  const pickMention = (picked: ThreadSummary) => {
    if (!mention) return;
    const name = nameOf(picked);
    const before = `${text.slice(0, mention.start)}@${name} `;
    caret.current = before.length;
    edit((d) => ({
      text: before + text.slice(mention.end).replace(/^ /, ""),
      threads: d.threads.some((r) => r.thread === picked.id) ? d.threads : [...d.threads, { thread: picked.id, title: name }],
    }));
    setMention(null);
  };

  /** Starts a mention at the caret, after a space unless one is there. */
  const startMention = () => {
    const box = input.current;
    const [from, to] = box ? [box.selectionStart, box.selectionEnd] : [text.length, text.length];
    const before = text.slice(0, from);
    const opened = `${before}${before && !/\s$/.test(before) ? " " : ""}@`;
    caret.current = opened.length;
    edit({ text: opened + text.slice(to) });
    setMention(matching({ start: opened.length - 1, end: opened.length, query: "" }));
    setActive(0);
    input.current?.focus();
  };

  /** With the list open, the arrows choose, Enter or Tab picks, and Escape closes it; while an input
   * method composes, every key is its own. */
  const mentionKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return false;
    const last = choices.length - 1;
    if (e.key === "ArrowDown") setActive((a) => Math.min(a + 1, last));
    else if (e.key === "ArrowUp") setActive((a) => Math.max(a - 1, 0));
    else if (e.key === "Enter" || e.key === "Tab") pickMention(choices[Math.min(active, last)]);
    else if (e.key === "Escape") setMention(null);
    else return false;
    e.preventDefault();
    return true;
  };

  const nameOfRef = (id: string, title: string | null) => {
    const known = snapshot.threads.find((t) => t.id === id);
    return known ? nameOf(known) : (title ?? "A thread");
  };

  return (
    <div className={`composer-area ${thread ? "" : "composer-area--new"}`}>
      {!!queued?.length && (
        <div className="queued">
          <span>Queued</span>
          <ol aria-label="Queued messages">
            {queued.map(({ id, message }) => <li key={id}>{message.text}</li>)}
          </ol>
        </div>
      )}
      {(pending?.request.kind === "question" || pending?.request.kind === "form") ? (
        <Question key={pending.id} pending={pending} />
      ) : pending ? (
        <Approval key={pending.id} pending={pending} />
      ) : null}
      <div className={`composer ${pending ? "composer--behind" : ""}`}>
        {mentioning && <MentionMenu groups={groups} active={active} onActive={setActive} onPick={pickMention} />}
        {(workflow || attachments.length > 0 || mentioned.length > 0) && (
          <div className="chips composer-chips">
            {workflow && (
              <span className="chip chip--workflow">
                {read ? (
                  <button className="chip-label" aria-label={`Read ${workflow.name}`} onClick={() => read(workflow.id)}>
                    <Icon name="book" /> {workflow.name}
                  </button>
                ) : (
                  <>
                    <Icon name="book" /> {workflow.name}
                  </>
                )}
                <button className="chip-pin" aria-label="Keep attached" title="Keep attached" aria-pressed={keep} onClick={() => select(workflow, !keep)}>
                  <Icon name="pin" />
                </button>
                <button className="chip-x" aria-label={`Remove ${workflow.name}`} onClick={() => select(null, false)}>
                  <Icon name="x" />
                </button>
              </span>
            )}
            {mentioned.map((r) => (
              <span key={r.thread} className="chip chip--thread">
                <Icon name="at" /> {nameOfRef(r.thread, r.title)}
                <button className="chip-x" aria-label={`Remove ${nameOfRef(r.thread, r.title)}`} onClick={() => edit((d) => ({ threads: d.threads.filter((x) => x.thread !== r.thread) }))}>
                  <Icon name="x" />
                </button>
              </span>
            ))}
            {attachments.map((a) => (
              <span key={a.path} className="chip" title={shortPath(a.path, root)}>
                <Icon name={a.kind === "image" ? "file" : "paperclip"} /> {a.path.split("/").pop()}
                <button className="chip-x" aria-label={`Remove ${shortPath(a.path, root)}`} onClick={() => edit((d) => ({ attachments: d.attachments.filter((x) => x.path !== a.path) }))}>
                  <Icon name="x" />
                </button>
              </span>
            ))}
          </div>
        )}
        <textarea
          ref={input}
          className="composer-input"
          rows={thread ? 1 : 3}
          placeholder={steer && running ? "Steer the turn" : thread ? "Reply" : "What should we work on?"}
          value={text}
          onChange={(e) => onChange(e.target.value, e.target.selectionStart, !!(e.nativeEvent as InputEvent).inputType?.startsWith("delete"))}
          onBlur={() => setMention(null)}
          onSelect={(e) => {
            // The caret moved away from the name being typed: the list closes.
            const box = e.currentTarget;
            if (open.current && (box.selectionStart !== box.selectionEnd || box.selectionStart !== open.current.end)) setMention(null);
          }}
          onKeyDown={(e) => {
            if (mentioning && mentionKey(e)) return;
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
            }
          }}
        />
        <div className="composer-line">
          {picker}
          {canAttach && <button className="quiet" aria-label="Attach files" title="Attach files" onClick={attach}>
            <Icon name="paperclip" />
          </button>}
          {canMention && <button className="quiet" aria-label="Mention a thread" title="Mention a thread" onMouseDown={(e) => e.preventDefault()} onClick={startMention}>
            <Icon name="at" />
          </button>}
          <WorkflowPicker workflows={workflows} picked={workflow} onPick={(w) => select(w, keep)} onOpen={() => void store.refreshWorkflows(project)} />
          {problem ? <span role="alert">{problem}</span>
            : checking ? <span className="faint" role="status">Checking…</span>
            : supplierMenu ? !running && <HarnessControls {...nativeOptions} />
            : needsSignIn ? <SignIn />
            : <Controls models={models} settings={settings} onChange={choose} />}
          <span className="composer-spacer" />
          {running && (!steer || !ready) && supports(snapshot, harness, "stop") && (
            <button className="send send--stop" aria-label="Stop" title="Stop" onClick={stop}>
              <Icon name="stop" />
            </button>
          )}
          {offersSend && (!running || ready) && (
            <button className={action === "Queue" ? "primary" : "send"} aria-label={action} title={action} disabled={!ready} onClick={send}>
              {action === "Queue" ? action : <Icon name="arrowUp" />}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
