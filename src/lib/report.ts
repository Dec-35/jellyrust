// Every error of the interface goes to the backend's reporter (report.rs),
// which scrubs, queues and sends it.
import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";

type Level = "error" | "warning";

export function report(level: Level, source: string, error: unknown) {
  const message = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
  const stack = error instanceof Error ? (error.stack ?? null) : null;
  // Not the wrapper below, and no console: a failing report must not report itself.
  void tauriInvoke("report_error", { level, source, message, stack }).catch(() => {});
}

/** `invoke`, reporting failures, including those the caller handles or ignores. */
export function invoke<T>(command: string, args?: InvokeArgs): Promise<T> {
  return tauriInvoke<T>(command, args).catch((e) => {
    report("warning", `command/${command}`, e);
    throw e;
  });
}

/** Catch what nothing else does. Call before the app is mounted. */
export function installErrorReporting() {
  window.addEventListener("error", (e) => report("error", "uncaught", e.error ?? e.message));
  window.addEventListener("unhandledrejection", (e) => {
    // Command failures are reported by `invoke` already.
    if (typeof e.reason !== "string") report("error", "unhandled-rejection", e.reason);
  });
  for (const [name, level] of [
    ["error", "error"],
    ["warn", "warning"],
  ] as const) {
    const print = console[name].bind(console);
    console[name] = (...args: unknown[]) => {
      print(...args);
      const error = args.find((a) => a instanceof Error);
      const text = args.map(String).join(" ");
      report(level, "console", error ? Object.assign(new Error(text), { stack: error.stack }) : text);
    };
  }
}
