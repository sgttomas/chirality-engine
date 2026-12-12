import type { Harness } from "../engine/types";
import { harnessNames, harnessState } from "../state/harness";
import { useStore, useStoreHandle } from "../state/store";

/** Only a URL explicitly supplied for sign-in is opened by the host. */
export function SignIn({ harness = "codex" }: { harness?: Harness }) {
  const store = useStoreHandle();
  const state = useStore((s) => harnessState(s.model!.snapshot, harness));
  if (!state?.capabilities.actions.includes("signIn")) return null;
  const { account, install } = state;
  const name = harnessNames[harness];
  if (account.state === "signingIn" || account.state === "browserSignIn") {
    return (
      <div className="first-use-actions">
        {account.state === "signingIn" ? (
          <button className="primary" onClick={() => store.attempt(() => store.host.openUrl(account.url))}>
            Open sign-in page
          </button>
        ) : <span role="status">Continue in your browser</span>}
        <button className="quiet" aria-label={account.state === "browserSignIn" ? `Cancel ${name} sign-in` : undefined}
          onClick={() => store.attempt(() => store.engine.cancelSignIn(harness))}>
          Cancel
        </button>
      </div>
    );
  }
  const signedIn = account.state === "signedIn";
  if (signedIn && harness === "codex") return <div className="faint">{account.email ?? "Signed in"}</div>;
  const action = signedIn ? "Sign in again" : "Sign in";
  return (
    <div className="first-use-actions">
      {signedIn && <span className="faint">Signed in</span>}
      <button className="primary" disabled={install.state !== "ready"}
        aria-label={harness === "codex" ? undefined : `${action} to ${name}`}
        onClick={() => store.attempt(() => store.engine.signIn(harness))}>
        {action}
      </button>
    </div>
  );
}
