// Spatial navigation: arrow keys / d-pad move focus to the nearest focusable
// element in that direction (geometry-based, so it works across rows, grids
// and the nav bar without per-view wiring).

export type Direction = "up" | "down" | "left" | "right";

const FOCUSABLE = 'button:not([disabled]):not([data-nofocus]), input:not([disabled]):not([data-nofocus]), select:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])';

function visible(el: HTMLElement): boolean {
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden";
}

function center(r: DOMRect) {
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
}

/** Overlap of two 1-D ranges (0 if disjoint). */
function overlap(a0: number, a1: number, b0: number, b1: number): number {
  return Math.max(0, Math.min(a1, b1) - Math.max(a0, b0));
}

export function moveFocus(dir: Direction): boolean {
  const current = document.activeElement as HTMLElement | null;
  // An open menu/dialog traps focus.
  const scope: ParentNode = document.querySelector<HTMLElement>('[role="menu"], [role="dialog"]') ?? document;
  const all = [...scope.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(visible);
  if (!current || current === document.body || !all.includes(current)) {
    const first =
      scope !== document ? all[0] : (document.querySelector<HTMLElement>("main [data-autofocus]") ?? all.find((e) => e.closest("main")));
    first?.focus();
    return !!first;
  }

  const r = current.getBoundingClientRect();
  const c = center(r);
  let best: HTMLElement | null = null;
  let bestScore = Infinity;

  for (const el of all) {
    if (el === current) continue;
    const er = el.getBoundingClientRect();
    const ec = center(er);
    const horizontal = dir === "left" || dir === "right";
    // Distance along the direction of travel; must be ahead of us.
    const ahead =
      dir === "right" ? er.left - r.right + r.width / 2
      : dir === "left" ? r.left - er.right + r.width / 2
      : dir === "down" ? er.top - r.bottom + r.height / 2
      : r.top - er.bottom + r.height / 2;
    const primary = horizontal ? (dir === "right" ? ec.x - c.x : c.x - ec.x) : dir === "down" ? ec.y - c.y : c.y - ec.y;
    if (primary <= 1 || ahead < -2) continue;
    // Prefer elements in the same row/column (overlapping on the cross axis).
    const lap = horizontal ? overlap(r.top, r.bottom, er.top, er.bottom) : overlap(r.left, r.right, er.left, er.right);
    const cross = lap > 0 ? 0 : horizontal ? Math.abs(ec.y - c.y) : Math.abs(ec.x - c.x);
    const score = primary + cross * 4;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }

  if (!best) return false;
  best.focus({ preventScroll: true });
  best.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  // Keep a little context above the focused row (sticky header covers the top).
  const top = best.getBoundingClientRect().top;
  if (top < 120) window.scrollBy({ top: top - 120, behavior: "smooth" });
  return true;
}
