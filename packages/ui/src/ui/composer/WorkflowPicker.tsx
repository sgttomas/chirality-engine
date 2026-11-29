import { createContext, useContext, useState } from "react";

import type { Workflow } from "../../engine/types";
import { sourceName } from "../../state/selectors";
import { Icon } from "../Icon";
import { useWorkflowReader } from "../panel";
import { Dropdown } from "./Dropdown";

/** The workflow names the picker lists before anything is typed, besides the project's own;
 * a search finds every workflow. Unset, the picker lists them all. */
export const FeaturedWorkflows = createContext<readonly string[] | undefined>(undefined);

/** The workflows listed for a query: every match, or with none typed the featured ones and the
 * project's own (all of them when nothing is featured). */
export function listedWorkflows(workflows: Workflow[], query: string, featured: readonly string[] | undefined): Workflow[] {
  const q = query.trim().toLowerCase();
  if (q) return workflows.filter((w) => w.name.toLowerCase().includes(q) || w.summary.toLowerCase().includes(q));
  if (!featured) return workflows;
  return workflows.filter((w) => w.source === "project" || featured.includes(w.name));
}

/** A workflow's source, beside its name. */
export function WorkflowSource({ source }: { source: string }) {
  return <span className={`workflow-source ${source === "project" ? "workflow-source--project" : ""}`}>{sourceName(source)}</span>;
}

/** Picks a workflow into the next message; with a side panel, each one's instructions can be read first. */
export function WorkflowPicker({ workflows, picked, onPick, onOpen }: { workflows: Workflow[]; picked: Workflow | null; onPick(w: Workflow | null): void; onOpen?(): void }) {
  const [query, setQuery] = useState("");
  const featured = useContext(FeaturedWorkflows);
  const read = useWorkflowReader();
  const shown = listedWorkflows(workflows, query, featured);
  if (workflows.length === 0) return null;
  return (
    <Dropdown
      title="Workflow"
      wide
      actions
      label={
        <>
          <Icon name="book" /> Workflow
        </>
      }
      value={shown.find((w) => w.id === picked?.id) ?? null}
      onOpen={onOpen}
      header={<input type="search" className="dropdown-search" placeholder="Find a workflow" value={query} autoFocus onChange={(e) => setQuery(e.target.value)} />}
      options={shown.map((w) => ({
        value: w,
        key: w.id,
        label: w.name,
        tag: <WorkflowSource source={w.source} />,
        detail: w.summary,
        action: read ? { text: "Read", label: `Read ${w.name} (${sourceName(w.source)})`, onClick: () => read(w.id) } : undefined,
      }))}
      onPick={(w) => {
        onPick(w);
        setQuery("");
      }}
    />
  );
}
