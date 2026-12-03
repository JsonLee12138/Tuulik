import { createFileRoute } from "@tanstack/react-router";
import { TuulikWorkbench } from "@/components/workbench/tuulik-workbench";

export const Route = createFileRoute("/")({
  component: WorkbenchRoute,
});

function WorkbenchRoute() {
  return <TuulikWorkbench />;
}
