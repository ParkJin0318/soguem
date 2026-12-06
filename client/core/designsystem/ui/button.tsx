import { type ButtonHTMLAttributes, type ReactNode, type Ref } from "react";
import { cn } from "../cn.ts";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "destructive";
export type ButtonSize = "xs" | "sm" | "md" | "lg";

const SIZE: Record<ButtonSize, string | undefined> = { xs: "ui-button-sm", sm: "ui-button-md", md: undefined, lg: "ui-button-lg" };
const VARIANT: Record<ButtonVariant, string | undefined> = { primary: "ui-button-primary", secondary: undefined, ghost: "ui-button-ghost", destructive: "ui-button-danger" };

type NativeButton = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "type"> & { ref?: Ref<HTMLButtonElement> };

function ButtonSpinner() {
  return <span aria-hidden="true" className="ui-spinner size-3.5" />;
}

export type ButtonProps = NativeButton & {
  label: string;
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: ReactNode;
  endContent?: ReactNode;
  children?: ReactNode;
  tooltip?: string;
  isDisabled?: boolean;
  isLoading?: boolean;
  type?: "button" | "submit" | "reset";
};

export function Button(props: ButtonProps) {
  const { label, variant = "secondary", size = "md", icon, endContent, children, tooltip, isDisabled, isLoading, disabled, className, type = "button", title, ...rest } = props;
  return (
    <button
      {...rest}
      type={type}
      aria-label={children === undefined ? undefined : rest["aria-label"] ?? label}
      title={tooltip ?? title}
      disabled={isDisabled === true || disabled === true}
      aria-busy={isLoading === true || undefined}
      data-pending={isLoading === true || undefined}
      className={cn("ui-button", SIZE[size], VARIANT[variant], className)}
    >
      {isLoading === true ? <ButtonSpinner /> : icon}
      {children ?? <span className="truncate">{label}</span>}
      {endContent}
    </button>
  );
}

export type IconButtonProps = NativeButton & {
  label: string;
  icon: ReactNode;
  variant?: "ghost" | "secondary" | "primary";
  size?: ButtonSize;
  tooltip?: string;
  isDisabled?: boolean;
  isLoading?: boolean;
  isPressed?: boolean;
  type?: "button" | "submit" | "reset";
};

const ICON_SIZE: Record<ButtonSize, string | undefined> = { xs: "sm", sm: "md", md: undefined, lg: "lg" };

export function IconButton(props: IconButtonProps) {
  const { label, icon, variant = "ghost", size = "md", tooltip, isDisabled, isLoading, isPressed, disabled, className, type = "button", title, ...rest } = props;
  return (
    <button
      {...rest}
      type={type}
      aria-label={label}
      title={tooltip ?? title ?? label}
      aria-pressed={isPressed}
      disabled={isDisabled === true || disabled === true}
      aria-busy={isLoading === true || undefined}
      data-pending={isLoading === true || undefined}
      data-size={ICON_SIZE[size]}
      className={cn("ui-icon-button", variant === "secondary" && "bg-control text-ink", variant === "primary" && "bg-ink text-app hover:bg-ink", className)}
    >
      {isLoading === true ? <ButtonSpinner /> : icon}
    </button>
  );
}

export function ToggleButton(props: Omit<ButtonProps, "variant"> & { isPressed: boolean; onPressedChange?: (pressed: boolean) => void; isIconOnly?: boolean }) {
  const { isPressed, onPressedChange, isIconOnly, onClick, icon, label, size = "md", className, ...rest } = props;
  if (isIconOnly === true) {
    return (
      <IconButton
        {...rest} label={label} icon={icon} size={size} isPressed={isPressed} className={className}
        onClick={(event) => { onClick?.(event); onPressedChange?.(!isPressed); }}
      />
    );
  }
  return (
    <Button
      {...rest} label={label} icon={icon} size={size} variant="ghost" aria-pressed={isPressed} className={className}
      onClick={(event) => { onClick?.(event); onPressedChange?.(!isPressed); }}
    />
  );
}

export function ButtonGroup(props: { label: string; size?: ButtonSize; children: ReactNode; className?: string }) {
  return (
    <div role="group" aria-label={props.label} className={cn("inline-flex items-center gap-1", props.className)}>
      {props.children}
    </div>
  );
}
