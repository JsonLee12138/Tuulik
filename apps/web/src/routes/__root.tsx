import type { ReactNode } from "react";
import {
  HeadContent,
  Outlet,
  Scripts,
  createRootRoute,
  useRouterState,
} from "@tanstack/react-router";
import { AppProviders } from "@/components/providers";
import { NotificationNavigationProvider } from "@/contexts/notification-navigation";
import { GlobalApprovalDialogHost } from "@/components/workbench/approval-confirm-dialog";
import { GlobalAppUpdateDialogHost } from "@/components/workbench/app-update-dialog";
import { GlobalExternalLinkDialogHost } from "@/components/workbench/external-link-confirm-dialog";
import { OnboardingTourController } from "@/components/workbench/onboarding-tour-controller";
import { GlobalReauthorizeDialogHost } from "@/components/workbench/reauthorize-account-dialog";
import { useDaemonEvents } from "@/hooks/use-daemon-events";
import { i18n } from "@/lib/i18n";
import appCss from "@/styles/globals.css?url";

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      { name: "viewport", content: "width=device-width, initial-scale=1" },
      { title: i18n.t("common:app.title") },
    ],
    links: [
      { rel: "icon", type: "image/svg+xml", href: "/favicon.svg" },
      { rel: "stylesheet", href: appCss },
    ],
  }),
  component: RootComponent,
});

function DaemonEventsBridge() {
  useDaemonEvents();

  return null;
}

function RootComponent() {
  const pathname = useRouterState({ select: (s) => s.location.pathname });
  const isApprovalWindow = pathname === "/approval-review";

  return (
    <RootDocument>
      <AppProviders>
        <DaemonEventsBridge />
        {isApprovalWindow ? (
          <>
            <Outlet />
            <GlobalExternalLinkDialogHost />
          </>
        ) : (
          <NotificationNavigationProvider>
            <Outlet />
            <GlobalApprovalDialogHost />
            <GlobalReauthorizeDialogHost />
            <GlobalExternalLinkDialogHost />
            <GlobalAppUpdateDialogHost />
            <OnboardingTourController />
          </NotificationNavigationProvider>
        )}
      </AppProviders>
    </RootDocument>
  );
}

function RootDocument({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <html lang="zh-CN" suppressHydrationWarning>
      <head>
        <HeadContent />
        {/* External synchronous first-paint theme boot script compliant with strict Tauri CSP (`script-src 'self'`). */}
        <script src="/theme-init.js" />
      </head>
      <body className="min-h-screen overflow-hidden bg-background text-foreground antialiased">
        {children}
        <Scripts />
      </body>
    </html>
  );
}
