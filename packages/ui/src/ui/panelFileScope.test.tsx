import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it } from "vitest";

import { bridge } from "../fake/fixtures";
import { Conversation, ConversationScope, EngineProvider, PanelContext, RightPanel, Store, standardTabs, usePanelState, type PanelView } from "../index";
import { fakeEngine, settle, testHost } from "../testing/render";

beforeEach(() => localStorage.clear());

it.each([
  ["above the provider", false],
  ["above the provider", true],
  ["outside a scope", true],
] as const)("keeps the file with the conversation when the panel is %s and the second edit is allowed=%s", async (layout, secondAllowed) => {
  let allow = true;
  const engine = fakeEngine({ autoAnswer: () => allow ? { kind: "allow" } : { kind: "decline" } });
  async function write() {
    const message = { text: "Write the scope.", attachments: [], threads: [], workflow: null };
    const id = await engine.startThread(bridge.id, "codex", message, { access: "ask", values: {} });
    await engine.settled(id);
    return id;
  }
  const first = await write();
  allow = secondAllowed;
  const second = await write();
  const store = new Store(engine, testHost);
  const seen: { thread?: string; file: string | null }[] = [];
  const tabs = standardTabs.map((tab) => ({
    ...tab,
    render: (p: PanelView) => {
      seen.push({ thread: p.view?.summary.id, file: p.file });
      return tab.render(p);
    },
  }));
  function Panels({ thread }: { thread: string }) {
    const control = usePanelState("changes");
    const parts = <><Conversation /><RightPanel tabs={tabs} /></>;
    return (
      <PanelContext.Provider value={control}>
        {layout === "above the provider"
          ? <EngineProvider store={store}>{parts}</EngineProvider>
          : <ConversationScope project={bridge.id} thread={thread}>{parts}</ConversationScope>}
      </PanelContext.Provider>
    );
  }
  const ui = (thread: string) => layout === "above the provider"
    ? <Panels thread={thread} />
    : <EngineProvider store={store}><Panels thread={thread} /></EngineProvider>;
  const app = render(ui(first));
  await act(() => store.start());
  await act(() => store.selectThread(first));
  await settle();
  const panel = screen.getByRole("complementary");
  await userEvent.click(within(panel).getByRole("button", { name: /SOW-01/ }));
  expect(seen.at(-1)?.file).toContain("SOW-01");
  if (layout === "above the provider") await act(() => store.selectThread(second));
  else app.rerender(ui(second));
  await settle();
  expect(seen.at(-1)?.thread).toBe(second);
  expect(seen.filter((view) => view.thread === second && view.file !== null)).toEqual([]);
});
