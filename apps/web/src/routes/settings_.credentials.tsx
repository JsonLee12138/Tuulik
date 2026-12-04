import { Navigate, createFileRoute, redirect } from "@tanstack/react-router";

export const Route = createFileRoute("/settings_/credentials")({
  beforeLoad: () => {
    throw redirect({
      to: "/settings",
      search: { tab: "credentials" },
      replace: true,
    });
  },
  component: SettingsCredentialsRedirectRoute,
});

function SettingsCredentialsRedirectRoute() {
  return <Navigate to="/settings" search={{ tab: "credentials" }} replace />;
}
