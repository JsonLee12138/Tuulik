import type { ReactNode } from "react";
import { Button, type ButtonProps } from "@/components/ui/button";
import {
  type AnimatedIconProps,
  useAnimatedIcon,
} from "@/hooks/use-animated-icon";

export interface AnimatedIconButtonProps extends ButtonProps {
  renderIcon: (iconProps: AnimatedIconProps) => ReactNode;
  iconPosition?: "start" | "end";
  animateInitial?: boolean;
  animateHover?: boolean;
}

export function AnimatedIconButton({
  renderIcon,
  iconPosition = "start",
  animateInitial = true,
  animateHover = true,
  disabled,
  loading,
  children,
  ...props
}: AnimatedIconButtonProps) {
  const anim = useAnimatedIcon({
    initial: animateInitial,
    hover: animateHover,
    enabled: !disabled && !loading,
  });

  const iconNode = renderIcon(anim.iconProps);

  return (
    <Button
      disabled={disabled}
      loading={loading}
      {...props}
      {...anim.triggerProps}
    >
      {iconPosition === "start" && iconNode}
      {children}
      {iconPosition === "end" && iconNode}
    </Button>
  );
}
