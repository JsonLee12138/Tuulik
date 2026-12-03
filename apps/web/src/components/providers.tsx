import { useState, type ReactNode } from "react";
import { AnimateUIProvider } from "@animate-ui/react/provider";
import { ReducedMotionConfig } from "@animate-ui/react/utils/motion";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Toaster } from "@/components/ui/toast";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ThemeProvider, type ThemePreference } from "@/lib/theme";
import type { TuulikTransport } from "@/services/transport";
import { TransportProvider } from "@/services/transport/context";

export function createAppQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: 1,
        refetchOnWindowFocus: false,
      },
    },
  });
}

export interface AppProvidersProps {
  children: ReactNode;
  queryClient?: QueryClient;
  transport?: TuulikTransport;
  defaultThemePreference?: ThemePreference;
}

export function AppProviders({
  children,
  queryClient: externalQueryClient,
  transport,
  defaultThemePreference,
}: AppProvidersProps) {
  const [internalQueryClient] = useState(createAppQueryClient);
  const queryClient = externalQueryClient ?? internalQueryClient;

  return (
    <AnimateUIProvider tempo={1}>
      <ReducedMotionConfig>
        <QueryClientProvider client={queryClient}>
          <TransportProvider transport={transport}>
            <ThemeProvider defaultPreference={defaultThemePreference}>
              <TooltipProvider delay={250}>
                <Toaster>{children}</Toaster>
              </TooltipProvider>
            </ThemeProvider>
          </TransportProvider>
        </QueryClientProvider>
      </ReducedMotionConfig>
    </AnimateUIProvider>
  );
}
