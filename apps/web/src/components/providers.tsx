import { useEffect, useState, type ReactNode } from "react";
import { AnimateUIProvider } from "@animate-ui/react/provider";
import { ReducedMotionConfig } from "@animate-ui/react/utils/motion";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { I18nextProvider } from "react-i18next";
import { Toaster } from "@/components/ui/toast";
import { TooltipProvider } from "@/components/ui/tooltip";
import { i18n, setAppLanguage, type SupportedLocale } from "@/lib/i18n";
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
  defaultLanguage?: SupportedLocale;
}

export function AppProviders({
  children,
  queryClient: externalQueryClient,
  transport,
  defaultThemePreference,
  defaultLanguage,
}: AppProvidersProps) {
  const [internalQueryClient] = useState(createAppQueryClient);
  const queryClient = externalQueryClient ?? internalQueryClient;

  useEffect(() => {
    if (defaultLanguage) {
      setAppLanguage(defaultLanguage);
    }
  }, [defaultLanguage]);

  return (
    <I18nextProvider i18n={i18n}>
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
    </I18nextProvider>
  );
}
