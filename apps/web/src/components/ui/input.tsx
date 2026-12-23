"use client";

import * as React from "react";
import { EyeIcon, EyeOffIcon } from "@animateicons/react/lucide";
import { Input as InputPrimitive } from "@base-ui/react/input";
import { XIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { createImeCompositionHandlers } from "@/lib/ime";
import { cn, isFunction } from "@/lib/utils";

const NON_CLEARABLE_TYPES = new Set([
  "button",
  "checkbox",
  "color",
  "file",
  "hidden",
  "image",
  "radio",
  "range",
  "reset",
  "submit",
]);

const BASE_INPUT_CLASSES =
  "h-8 w-full min-w-0 rounded-lg border border-input bg-transparent px-2.5 py-1 text-base transition-colors outline-none file:inline-flex file:h-6 file:border-0 file:bg-transparent file:text-sm file:font-medium file:text-foreground placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:cursor-not-allowed disabled:bg-input/50 disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 md:text-sm dark:bg-input/30 dark:disabled:bg-input/80 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40";

const WRAPPER_CLASSES =
  "flex h-8 w-full min-w-0 items-center rounded-lg border border-input bg-transparent transition-colors dark:bg-input/30 has-[>input:focus-visible]:border-ring has-[>input:focus-visible]:ring-3 has-[>input:focus-visible]:ring-ring/50 has-[>input:disabled]:pointer-events-none has-[>input:disabled]:cursor-not-allowed has-[>input:disabled]:bg-input/50 has-[>input:disabled]:opacity-50 dark:has-[>input:disabled]:bg-input/80 has-[>input[aria-invalid=true]]:border-destructive has-[>input[aria-invalid=true]]:ring-3 has-[>input[aria-invalid=true]]:ring-destructive/20 dark:has-[>input[aria-invalid=true]]:border-destructive/50 dark:has-[>input[aria-invalid=true]]:ring-destructive/40";

export interface InputProps extends React.ComponentProps<"input"> {
  /** Callback fired by the underlying Base UI Input primitive when the value changes. */
  onValueChange?: React.ComponentProps<typeof InputPrimitive>["onValueChange"];
  /** Shows a clear button inside the input when non-empty and editable. */
  clearable?: boolean;
  /** Callback invoked after the input value is cleared via the clear button. */
  onClear?: () => void;
  /** Custom icon rendered inside the clear button. */
  clearIcon?: React.ReactNode;
  /** Shows a visibility toggle button when `type="password"` (defaults to `true` for password inputs). */
  passwordToggle?: boolean;
}

function Input({
  ref,
  className,
  type,
  value,
  defaultValue,
  disabled,
  readOnly,
  onChange,
  onCompositionStart,
  onCompositionEnd,
  onKeyDown,
  clearable = false,
  onClear,
  clearIcon,
  passwordToggle,
  ...restProps
}: InputProps) {
  const inputRef = React.useRef<HTMLInputElement | null>(null);
  const isComposingRef = React.useRef(false);
  const imeHandlers = createImeCompositionHandlers<HTMLInputElement>({
    isComposingRef,
    onCompositionStart,
    onCompositionEnd,
    onKeyDown,
  });

  const passwordIcon = useAnimatedIcon({
    initial: false,
    hover: true,
    click: true,
    enabled: !disabled,
  });

  const [uncontrolledValue, setUncontrolledValue] = React.useState(() =>
    defaultValue !== undefined && defaultValue !== null ? String(defaultValue) : "",
  );

  const [showPassword, setShowPassword] = React.useState(false);
  const [prevDisabled, setPrevDisabled] = React.useState(disabled);

  if (disabled !== prevDisabled) {
    setPrevDisabled(disabled);

    if (disabled) {
      setShowPassword(false);
    }
  }

  const normalizedType = type?.toLowerCase();

  const canClear =
    Boolean(clearable) && !(normalizedType && NON_CLEARABLE_TYPES.has(normalizedType));

  const hasPasswordToggle = normalizedType === "password" && passwordToggle !== false;
  const isControlled = value !== undefined;

  const setInputRef = React.useCallback(
    (node: HTMLElement | null) => {
      const inputEl = node instanceof HTMLInputElement ? node : null;
      inputRef.current = inputEl;

      if (isFunction(ref)) {
        ref(inputEl);
      } else if (ref) {
        ref.current = inputEl;
      }
    },
    [ref],
  );

  React.useEffect(() => {
    if (!canClear && !hasPasswordToggle) {
      return;
    }

    const form = inputRef.current?.form;

    if (!form) {
      return;
    }

    const handleReset = () => {
      if (hasPasswordToggle) {
        setShowPassword(false);
      }

      if (!isControlled) {
        queueMicrotask(() => {
          if (inputRef.current) {
            setUncontrolledValue(inputRef.current.value);
          }
        });
      }
    };

    form.addEventListener("reset", handleReset);

    return () => {
      form.removeEventListener("reset", handleReset);
    };
  }, [canClear, hasPasswordToggle, isControlled]);

  if (!canClear && !hasPasswordToggle) {
    return (
      <InputPrimitive
        ref={setInputRef}
        type={type}
        data-slot="input"
        className={cn(BASE_INPUT_CLASSES, className)}
        value={value}
        defaultValue={defaultValue}
        disabled={disabled}
        readOnly={readOnly}
        onChange={onChange}
        {...restProps}
        onCompositionStart={imeHandlers.onCompositionStart}
        onCompositionEnd={imeHandlers.onCompositionEnd}
        onKeyDown={imeHandlers.onKeyDown}
      />
    );
  }

  const hasValue = isControlled
    ? value !== null && String(value).length > 0
    : uncontrolledValue.length > 0;

  const showClear = canClear && hasValue && !disabled && !readOnly;
  const showPasswordToggle = hasPasswordToggle && !disabled;
  const isPasswordVisible = showPassword && !disabled;
  const resolvedType = hasPasswordToggle && isPasswordVisible ? "text" : type;

  const handleChange = (event: React.ChangeEvent<HTMLInputElement>) => {
    if (!isControlled) {
      setUncontrolledValue(event.currentTarget.value);
    }

    onChange?.(event);
  };

  const handleClear = (event: React.MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    const el = inputRef.current;

    if (!el || disabled || readOnly) {
      return;
    }

    const valueDescriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");

    if (valueDescriptor?.set) {
      valueDescriptor.set.call(el, "");
    } else {
      el.value = "";
    }

    el.dispatchEvent(new Event("input", { bubbles: true }));

    if (!isControlled) {
      setUncontrolledValue("");
    }

    onClear?.();
    el.focus();
  };

  const handleTogglePassword = (event: React.MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    setShowPassword((prev) => !prev);
  };

  return (
    <div data-slot="input-wrapper" className={cn(WRAPPER_CLASSES, className)}>
      <InputPrimitive
        ref={setInputRef}
        type={resolvedType}
        data-slot="input"
        className={cn(
          "h-full min-w-0 flex-1 bg-transparent py-1 pl-2.5 text-base outline-none placeholder:text-muted-foreground disabled:pointer-events-none disabled:cursor-not-allowed md:text-sm",
          showClear || showPasswordToggle ? "pr-1" : "pr-2.5",
          hasPasswordToggle && "[&::-ms-reveal]:hidden [&::-ms-clear]:hidden",
          canClear &&
            normalizedType === "search" &&
            "[&::-webkit-search-cancel-button]:hidden [&::-webkit-search-decoration]:hidden",
        )}
        value={value}
        defaultValue={defaultValue}
        disabled={disabled}
        readOnly={readOnly}
        onChange={handleChange}
        {...restProps}
        onCompositionStart={imeHandlers.onCompositionStart}
        onCompositionEnd={imeHandlers.onCompositionEnd}
        onKeyDown={imeHandlers.onKeyDown}
      />
      {(showClear || showPasswordToggle) && (
        <div data-slot="input-actions" className="flex shrink-0 items-center gap-1 pr-2">
          {showClear && (
            <Button
              type="button"
              variant="plain"
              size="icon-xs"
              data-slot="input-clear"
              aria-label="Clear input"
              onClick={handleClear}
              className="size-5 rounded-sm focus-visible:ring-1 [&_svg:not([class*='size-'])]:size-3.5"
            >
              {clearIcon ?? <XIcon aria-hidden="true" />}
            </Button>
          )}
          {showPasswordToggle && (
            <Button
              type="button"
              variant="plain"
              size="icon-xs"
              data-slot="input-password-toggle"
              aria-label={isPasswordVisible ? "Hide password" : "Show password"}
              aria-pressed={isPasswordVisible}
              onMouseDown={(event) => event.preventDefault()}
              className="size-5 rounded-sm focus-visible:ring-1 [&_svg:not([class*='size-'])]:size-3.5"
              {...passwordIcon.getTriggerProps({ onClick: handleTogglePassword })}
            >
              {isPasswordVisible ? (
                <EyeOffIcon {...passwordIcon.iconProps} size={14} className="size-3.5" />
              ) : (
                <EyeIcon {...passwordIcon.iconProps} size={14} className="size-3.5" />
              )}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

export { Input };
