import type { EngineClient } from "./client";
import type { Project } from "./types";

export async function probe(client: EngineClient, path: string): Promise<Project> {
  return client.probeProject(path);
}
