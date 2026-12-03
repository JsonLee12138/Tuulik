import {
  BellRingIcon,
  CpuIcon,
  LayersIcon,
} from "lucide-react";
import { AiEnginePanel } from "@/components/settings/ai-engine-panel";
import { NotificationPolicyPanel } from "@/components/settings/notification-policy-panel";
import { RulesMemoryPanel } from "@/components/settings/rules-memory-panel";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import type { AiRoutingStatus, DaemonStatus } from "@/services/transport";

export interface AiRoutingSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  aiRoutingStatus: AiRoutingStatus | undefined;
  daemonStatus: DaemonStatus | undefined;
  isLoading?: boolean;
  error?: unknown;
  onRetry?: () => void;
  defaultTab?: "ai" | "notifications" | "rules";
}

export function AiRoutingSheet({
  open,
  onOpenChange,
  aiRoutingStatus,
  daemonStatus,
  defaultTab = "ai",
}: AiRoutingSheetProps) {
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="right"
        className="flex w-full flex-col gap-0 p-0 data-[side=right]:w-full data-[side=right]:sm:max-w-2xl"
      >
        <SheetHeader className="border-b border-border px-5 py-4">
          <div className="flex items-center gap-2">
            <CpuIcon className="size-4.5 text-foreground" aria-hidden="true" />
            <SheetTitle>AI 引擎、风铃通知与规则记忆</SheetTitle>
          </div>
          <SheetDescription>
            遵循 ADR-003 统一多 AI 能力槽位（DecisionSlot + GenerativeSlot）、风铃通知节奏与 L0 硬规则管理。
          </SheetDescription>
        </SheetHeader>

        <ScrollArea className="min-h-0 flex-1">
          <div className="p-4 sm:p-5">
            <Tabs defaultValue={defaultTab} className="gap-4">
              <TabsList className="w-full">
                <TabsTrigger value="ai" className="flex-1 gap-1.5 text-xs">
                  <CpuIcon className="size-3.5" aria-hidden="true" />
                  AI 引擎
                </TabsTrigger>
                <TabsTrigger value="notifications" className="flex-1 gap-1.5 text-xs">
                  <BellRingIcon className="size-3.5" aria-hidden="true" />
                  风铃通知策略
                </TabsTrigger>
                <TabsTrigger value="rules" className="flex-1 gap-1.5 text-xs">
                  <LayersIcon className="size-3.5" aria-hidden="true" />
                  规则与 AI 记忆
                </TabsTrigger>
              </TabsList>

              <TabsContent value="ai" className="min-w-0">
                <AiEnginePanel aiRoutingStatus={aiRoutingStatus} />
              </TabsContent>

              <TabsContent value="notifications" className="min-w-0">
                <NotificationPolicyPanel />
              </TabsContent>

              <TabsContent value="rules" className="min-w-0">
                <RulesMemoryPanel daemonStatus={daemonStatus} />
              </TabsContent>
            </Tabs>
          </div>
        </ScrollArea>
      </SheetContent>
    </Sheet>
  );
}
