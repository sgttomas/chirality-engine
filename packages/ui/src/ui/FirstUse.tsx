import type { ReactNode } from "react";

import { accountOf, harnessNames, harnessState, installText, readyHarnesses, supports } from "../state/harness";
import { useStore, useStoreHandle } from "../state/store";
import { HarnessActions } from "./Harnesses";
import { SignIn } from "./SignIn";
import "./styles/first-use.css";

export { SignIn };

/** Install and sign in with a supplier, then choose a project folder. */
export function FirstUse({ brand = "Chirality" }: { brand?: ReactNode }) {
  const store = useStoreHandle();
  const snapshot = useStore((s) => s.model!.snapshot);
  const ready = readyHarnesses(snapshot);
  const codexReady = ready.includes("codex");
  const nativeReady = ready.some((h) => h !== "codex");
  const signedIn = accountOf(snapshot, "codex").state === "signedIn";
  const canAdd = nativeReady || signedIn;
  const codexRuntime = harnessState(snapshot, "codex")?.runtime;

  const addProject = () => void store.addProjectFolder();
  const steps: { title: string; state: "done" | "current" | ""; body?: ReactNode }[] = [];
  if (codexReady && supports(snapshot, "codex", "signIn")) steps.push({ title: "Sign in with ChatGPT", state: signedIn ? "done" : canAdd ? "" : "current", body: <SignIn /> });
  steps.push({
    title: "Add a project folder",
    state: canAdd ? "current" : "",
    body: canAdd && (
      <div className="first-use-actions">
        <button className="primary" onClick={addProject}>Choose folder</button>
      </div>
    ),
  });
  steps.push({ title: "Start", state: "" });

  return (
    <main className="first-use">
      <div className="first-use-card">
        <h1 className="brand">{brand}</h1>
        <HarnessList />
        {ready.length > 0 && (
          <ol className="first-use-steps">
            {steps.map((step, i) => (
              <li key={step.title} className={step.state}>
                <span className="first-use-n">{i + 1}</span>
                <div>
                  <div className="first-use-title">{step.title}</div>
                  {step.body}
                </div>
              </li>
            ))}
          </ol>
        )}
        {codexReady && codexRuntime?.state === "failed" && <p className="first-use-error">{codexRuntime.message}</p>}
      </div>
    </main>
  );
}

/** Each harness with its installation and the actions available before the first project. */
export function HarnessList() {
  const harnesses = useStore((s) => s.model!.snapshot.harnesses);
  return (
    <ul className="first-use-harnesses" aria-label="Harnesses">
      {harnesses.map((h) => (
        <li key={h.harness} className={h.install.state === "ready" ? "ready" : ""}>
          <span className="first-use-harness">{harnessNames[h.harness]}</span>
          <span className="faint">{installText(h)}</span>
          <HarnessActions state={h} showAccount={h.harness !== "codex"} />
        </li>
      ))}
    </ul>
  );
}
