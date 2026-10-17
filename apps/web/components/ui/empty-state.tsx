import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

type EmptyStateProps = {
  icon: LucideIcon;
  /** Why this screen exists / why it is empty. */
  title: string;
  /** What the user is missing. */
  description: string;
  /** How to fix it. */
  action?: ReactNode;
  hint?: string;
  className?: string;
};

export function EmptyState({
  icon: Icon,
  title,
  description,
  action,
  hint,
  className,
}: EmptyStateProps) {
  return (
    <Card
      className={cn("flex flex-col items-center px-6 py-14 text-center", className)}
    >
      <div className="flex size-11 items-center justify-center rounded-lg border border-line bg-raised">
        <Icon className="size-5 text-subtle" aria-hidden />
      </div>
      <h3 className="mt-4 text-[15px] font-semibold tracking-tight">{title}</h3>
      <p className="mt-1.5 max-w-md text-balance text-[13px] leading-relaxed text-muted">
        {description}
      </p>
      {action ? <div className="mt-5">{action}</div> : null}
      {hint ? (
        <p className="mt-4 border-t border-line pt-3 text-xs text-subtle">{hint}</p>
      ) : null}
    </Card>
  );
}
