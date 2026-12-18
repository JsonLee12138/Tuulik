import { createContext, useContext, useMemo, type ReactNode } from "react";
import { createTuulikTransport, type TuulikTransport } from "./index";

const TransportContext = createContext<TuulikTransport | null>(null);

export interface TransportProviderProps {
  transport?: TuulikTransport;
  children: ReactNode;
}

export function TransportProvider({ transport, children }: TransportProviderProps) {
  const resolved = useMemo(() => transport ?? createTuulikTransport(), [transport]);

  return <TransportContext.Provider value={resolved}>{children}</TransportContext.Provider>;
}

export function useTuulikTransport(): TuulikTransport {
  const transport = useContext(TransportContext);

  if (!transport) {
    throw new Error("useTuulikTransport must be used within a TransportProvider");
  }

  return transport;
}
