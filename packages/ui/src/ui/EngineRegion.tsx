import { createContext, useContext, type ReactNode } from "react";

import { useTheme } from "./theme";

const InsideRegion = createContext(false);

/** Applies the engine theme to a group of parts, leaving the surrounding application alone. */
export function EngineRegion({ children }: { children: ReactNode }) {
  const inside = useContext(InsideRegion);
  const theme = useTheme();
  if (inside) return children;
  return (
    <InsideRegion.Provider value={true}>
      <div className="chirality" data-theme={theme}>{children}</div>
    </InsideRegion.Provider>
  );
}
