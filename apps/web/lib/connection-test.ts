import { toast } from "sonner";
import type { TestResult } from "@/lib/api/types";
import { errorMessage } from "@/lib/format";

/** Shows the progress and result of a connection test. A failed test is an error, not a success. */
export function toastConnectionTest(run: Promise<TestResult>, name: string) {
  const passed = run.then((result) => {
    if (!result.ok) throw new Error(result.error?.message ?? "The server did not say why.");
    return result;
  });
  toast.promise(passed, {
    loading: `Testing ${name}…`,
    success: (result) =>
      result.latency_ms == null ? `${name} works` : `${name} works, answered in ${result.latency_ms} ms`,
    error: (error: unknown) => `${name} failed the test. ${errorMessage(error)}`,
  });
}
