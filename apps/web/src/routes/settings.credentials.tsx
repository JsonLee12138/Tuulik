import { createFileRoute } from "@tanstack/react-router";
import { SettingsCredentialsPage } from "@/components/settings/settings-credentials-page";

export const Route = createFileRoute("/settings/credentials")({
  component: SettingsCredentialsRoute,
});

function SettingsCredentialsRoute() {
  return <SettingsCredentialsPage />;
}
