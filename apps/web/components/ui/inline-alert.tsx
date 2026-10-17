import { TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

type InlineAlertProps = {
  title?: string;
  message: string;
  onRetry?: () => void;
  retrying?: boolean;
  className?: string;
  children?: ReactNode;
};

export function InlineAlert({
  title = "Something went wrong",
  message,
  onRetry,
  retrying,
  className,
  children,
}: InlineAlertProps) {
  return (
    <Card
      role="alert"
      className={cn("flex flex-col gap-2.5 border-danger/30 px-5 py-4", className)}
    >
      <div className="flex items-start gap-3">
        <TriangleAlert className="mt-0.5 size-4 shrink-0 text-danger" aria-hidden />
        <div className="min-w-0">
          <p className="text-[13px] font-medium text-fg">{title}</p>
          <p className="mt-0.5 text-[13px] text-muted [overflow-wrap:anywhere]">
            {message}
          </p>
        </div>
        {onRetry ? (
          <Button
            variant="secondary"
            size="sm"
            onClick={onRetry}
            disabled={retrying}
            className="ml-auto shrink-0"
          >
            Retry
          </Button>
        ) : null}
      </div>
      {children ? <div className="pl-7">{children}</div> : null}
    </Card>
  );
}
