import { QueryClient } from "@tanstack/react-query";
import {
  Navigate,
  Outlet,
  RouterProvider,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  redirect,
  useNavigate,
} from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { AppProviders } from "@/components/providers";
import { SettingsPage } from "@/components/settings/settings-page";
import { parseSettingsTab } from "@/components/settings/settings-tabs";
import { Route as SettingsRouteDef } from "@/routes/settings";
import { Route as SettingsCredentialsRedirectDef } from "@/routes/settings_.credentials";
import { BrowserMockTransport } from "@/services/transport";

function createTestSettingsRouter(initialEntry = "/settings/credentials") {
  const rootRoute = createRootRoute({
    component: () => <Outlet />,
  });

  const indexRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "/",
    component: () => <main>工作台首页占位</main>,
  });

  const settingsRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "/settings",
    validateSearch: (search: Record<string, unknown>) => ({
      tab: parseSettingsTab(search.tab),
    }),
    component: function SettingsTestComponent() {
      const { tab } = settingsRoute.useSearch();
      const navigate = useNavigate();
      return (
        <SettingsPage
          activeTab={tab}
          onTabChange={(nextTab) => {
            void navigate({
              to: "/settings",
              search: { tab: nextTab },
              replace: true,
            });
          }}
          onReturnToInbox={() => {
            void navigate({ to: "/" });
          }}
        />
      );
    },
  });

  const credentialsRedirectRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "/settings/credentials",
    beforeLoad: () => {
      throw redirect({
        to: "/settings",
        search: { tab: "credentials" },
        replace: true,
      });
    },
    component: () => (
      <Navigate to="/settings" search={{ tab: "credentials" }} replace />
    ),
  });

  const routeTree = rootRoute.addChildren([
    indexRoute,
    settingsRoute,
    credentialsRedirectRoute,
  ]);

  return createRouter({
    routeTree,
    history: createMemoryHistory({ initialEntries: [initialEntry] }),
  });
}

describe("/settings/credentials redirect route", () => {
  it("redirects /settings/credentials to /settings?tab=credentials with h1 -> h2 hierarchy and returns to /", async () => {
    expect(SettingsRouteDef.options.component).toBeTypeOf("function");
    expect(SettingsCredentialsRedirectDef.options.beforeLoad).toBeTypeOf("function");

    const user = userEvent.setup();
    const router = createTestSettingsRouter("/settings/credentials");
    const queryClient = new QueryClient({
      defaultOptions: {
        queries: { retry: false, gcTime: 0 },
      },
    });

    render(
      <AppProviders
        queryClient={queryClient}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <RouterProvider router={router} />
      </AppProviders>,
    );

    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/settings");
      expect(router.state.location.search).toEqual({ tab: "credentials" });
    });

    expect(
      await screen.findByRole("heading", { level: 1, name: "Tuulik 设置 · 凭据管理" }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { level: 2, name: "已配置凭据" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { level: 2, name: "新增加密凭据" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("heading", { level: 3 })).not.toBeInTheDocument();
    expect(await screen.findByText("个人主邮箱 OAuth 令牌")).toBeInTheDocument();

    // Clicking "返回收件箱" navigates cleanly back to "/"
    await user.click(screen.getByRole("button", { name: /返回收件箱/ }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/");
    });
    expect(await screen.findByText("工作台首页占位")).toBeInTheDocument();
  });
});
