import { useEffect, useRef, useState } from "react";

import type { HarnessState } from "../engine/types";
import { harnessNames, hasLiveWork, installText, meetsMinimum } from "../state/harness";
import { useStore, useStoreHandle } from "../state/store";
import { SignIn } from "./SignIn";
import "./styles/harnesses.css";

/** Each harness with its version, Install, Update, Roll back, Apply, progress with Cancel, and
 * what failed. Opening it reads each harness's channel for updates. */
export function Harnesses() {
  const store = useStoreHandle();
  const harnesses = useStore((s) => s.model!.snapshot.harnesses);
  useEffect(() => {
    // Turned off by the application, or offline: nothing to show.
    store.engine.checkHarnessUpdates().catch(() => {});
  }, [store]);
  return (
    <ul className="harnesses" aria-label="Harnesses">
      {harnesses.map((h) => (
        <li key={h.harness} className={h.install.state === "ready" ? "ready" : ""}>
          <span className="harness-name">{harnessNames[h.harness]}</span>
          <span className="faint">{installText(h)}</span>
          <HarnessActions state={h} />
        </li>
      ))}
    </ul>
  );
}

/** A managed harness has a version installed, usable or too old. */
const managedInstalled = (h: HarnessState) => h.managed && (h.install.state === "ready" || h.install.state === "incompatible");

function usableUpdate({ managed, install, minimumVersion }: HarnessState) {
  const version = managed && "updateAvailable" in install && install.updateAvailable;
  return version && meetsMinimum(version, minimumVersion) ? version : null;
}

/** A harness needs the person: an update is available, or Codex runs another version than the one installed. */
export function needsAttention(harnesses: HarnessState[]) {
  return harnesses.some((h) => usableUpdate(h) || h.pendingRestart);
}

/** A host can limit the actions to installation and repair with `installOnly`. */
export function HarnessActions({ state, installOnly = false, showAccount = true }: { state: HarnessState; installOnly?: boolean; showAccount?: boolean }) {
  const store = useStoreHandle();
  const { harness, install, operation } = state;
  const busy = useStore((s) => state.pendingRestart && hasLiveWork(s.model!.snapshot));
  const name = harnessNames[harness];
  const act = (call: () => Promise<void>) => () => void store.attempt(call);
  const engine = store.engine;
  const signingIn = state.account.state === "browserSignIn" || state.account.state === "signingIn";
  const account = !installOnly && showAccount && state.capabilities.actions.includes("signIn");
  if (account && signingIn) return <div className="harness-actions"><SignIn harness={harness} /></div>;
  if (operation && operation.state !== "failed") {
    return (
      <div className="harness-actions">
        <span className="harness-progress" role="status">
          {operation.state === "updating" ? `Updating to ${operation.toVersion}` : "Installing"} {progress(operation.bytes, operation.total)}
        </span>
        <button className="quiet" aria-label={`Cancel ${name}`} onClick={act(() => engine.cancelHarnessInstall(harness))}>
          Cancel
        </button>
      </div>
    );
  }
  const installed = install.state === "ready" || install.state === "incompatible" ? install : null;
  const tooOld = install.state === "incompatible";
  const update = usableUpdate(state);
  const buttons = [];
  if (account && install.state === "ready") buttons.push(<SignIn key="sign-in" harness={harness} />);
  if (state.managed && (!installed || (tooOld && !update)) && install.state !== "checking") {
    buttons.push(
      <button key="install" className="primary" aria-label={`Install ${name}`} onClick={act(() => engine.installHarness(harness))}>
        Install
      </button>,
    );
  }
  if ((!installOnly || tooOld) && update) {
    buttons.push(
      <button key="update" aria-label={`Update ${name}`} onClick={act(() => engine.updateHarness(harness))}>
        Update to {update}
      </button>,
    );
  }
  if (!installOnly && state.managed && installed?.rollbackVersion) {
    buttons.push(
      <button
        key="rollback"
        className="quiet"
        aria-label={`Roll back ${name}`}
        disabled={!meetsMinimum(installed.rollbackVersion, state.minimumVersion)}
        onClick={act(() => engine.rollbackHarness(harness))}
      >
        Roll back to {installed.rollbackVersion}
      </button>,
    );
  }
  if (!installOnly && state.pendingRestart) {
    buttons.push(<span key="running" className="faint">Running {state.runningVersion}</span>);
    buttons.push(
      <button key="apply" aria-label={`Apply ${name} update`} disabled={busy} onClick={act(() => engine.applyHarnessUpdate(harness))}>
        Apply
      </button>,
    );
  }
  if (buttons.length === 0 && operation?.state !== "failed") return null;
  return (
    <div className="harness-actions">
      {buttons}
      {operation?.state === "failed" && <p className="harness-error">{operation.message}</p>}
    </div>
  );
}

/** How much of a download has arrived. */
function progress(bytes: number, total: number | null) {
  if (total) return `${Math.min(100, Math.floor((bytes / total) * 100))}%`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** The navigator's quiet way to the harnesses: marked when one needs the person. */
export function HarnessesButton() {
  const store = useStoreHandle();
  const attention = useStore((s) => needsAttention(s.model!.snapshot.harnesses));
  const installed = useStore((s) => s.model!.snapshot.harnesses.some(managedInstalled));
  const [open, setOpen] = useState(false);
  const checked = useRef(false);
  useEffect(() => {
    if (!installed || checked.current) return;
    checked.current = true;
    // Once as the workspace opens, so the mark shows an update. Turned off, or offline: nothing to show.
    store.engine.checkHarnessUpdates().catch(() => {});
  }, [installed, store]);
  return (
    <div className="nav-harnesses" onKeyDown={(e) => e.key === "Escape" && setOpen(false)}>
      <button className="quiet nav-harnesses-button" aria-expanded={open} onClick={() => setOpen(!open)}>
        Harnesses
        {attention && <span className="mark mark--finished" aria-label="Update available" />}
      </button>
      {open && (
        <div className="menu nav-harnesses-menu" role="dialog" aria-label="Manage harnesses">
          <Harnesses />
        </div>
      )}
    </div>
  );
}
