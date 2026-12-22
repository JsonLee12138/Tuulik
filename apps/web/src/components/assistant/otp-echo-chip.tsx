import * as React from "react";
import { useQuery } from "@tanstack/react-query";
import { CheckIcon, CopyIcon } from "@animateicons/react/lucide";
import { ShieldIcon } from "lucide-react";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { useTuulikTransport } from "@/services/transport/context";
import { toast } from "@/components/ui/toast";

export interface OtpEchoChipProps {
  messageId: string;
  maskOtpInDisplay: boolean;
}

export function OtpEchoChip({ messageId, maskOtpInDisplay }: OtpEchoChipProps) {
  const transport = useTuulikTransport();
  const [copied, setCopied] = React.useState(false);
  const copyIcon = useAnimatedIcon({ initial: true, hover: true });
  const checkIcon = useAnimatedIcon({ initial: true, hover: true });

  const otpQuery = useQuery({
    queryKey: ["message-otp-display", messageId, maskOtpInDisplay],
    enabled: !maskOtpInDisplay,
    queryFn: async () => {
      if (!transport.getMessageOtpDisplay) {
        return { messageId, hasOtp: true, masked: maskOtpInDisplay, code: null };
      }

      return transport.getMessageOtpDisplay(messageId);
    },
    staleTime: 30_000,
  });

  const handleCopy = async () => {
    try {
      const res = await transport.copyMessageOtp({ messageId });

      if (res.copied) {
        setCopied(true);
        toast.add({ type: "success", title: "验证码已复制" });
        setTimeout(() => setCopied(false), 1800);
      } else {
        toast.add({ type: "error", title: "未找到可复制的验证码" });
      }
    } catch {
      toast.add({ type: "error", title: "复制验证码失败" });
    }
  };

  const displayText =
    maskOtpInDisplay || otpQuery.data?.masked || !otpQuery.data?.code
      ? "••••••"
      : otpQuery.data.code;

  return (
    <span className="inline-flex items-center gap-1 rounded-md border border-border bg-muted/60 px-1.5 py-0.5 align-middle font-mono text-xs text-foreground">
      {maskOtpInDisplay && (
        <ShieldIcon className="size-3 text-muted-foreground" aria-hidden="true" />
      )}
      <span data-testid={`otp-echo-${messageId}`}>{displayText}</span>
      <Tooltip>
        <TooltipTrigger
          render={
            <button
              type="button"
              onClick={() => void handleCopy()}
              className="inline-flex size-4 items-center justify-center rounded-sm text-muted-foreground transition-colors hover:bg-background hover:text-foreground"
              aria-label="复制验证码"
              {...(copied ? checkIcon.triggerProps : copyIcon.triggerProps)}
            />
          }
        >
          {copied ? (
            <CheckIcon size={12} className="size-3 text-emerald-600" {...checkIcon.iconProps} />
          ) : (
            <CopyIcon size={12} className="size-3" {...copyIcon.iconProps} />
          )}
        </TooltipTrigger>
        <TooltipContent side="top">{copied ? "已复制" : "复制验证码"}</TooltipContent>
      </Tooltip>
    </span>
  );
}
