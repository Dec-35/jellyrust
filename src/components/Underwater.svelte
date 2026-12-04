<script lang="ts">
  // Ambient "underwater" backdrop for the Search page: a blue glow from the
  // top that fades into the page, soft light rays swaying very slowly, and
  // glowing particles drifting up. One canvas; sprites are pre-rendered so a
  // frame is a few drawImage calls. Pauses when hidden; still frame with
  // reduced motion.
  import { onMount } from "svelte";

  const FPS = 30;
  const RAYS = 7;
  const DOTS = 40;

  let canvas = $state<HTMLCanvasElement>();

  interface Ray { x: number; width: number; angle: number; sway: number; speed: number; phase: number; alpha: number }
  interface Dot { x: number; y: number; r: number; vy: number; wobble: number; phase: number; alpha: number; twinkle: number }

  const rand = (a: number, b: number) => a + Math.random() * (b - a);

  /** "r g b" from a CSS custom property holding a hex colour. */
  function cssRgb(name: string, fallback: string): string {
    const hex = getComputedStyle(document.documentElement).getPropertyValue(name).trim() || fallback;
    const n = parseInt(hex.replace("#", "").slice(0, 6), 16);
    return `${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}`;
  }

  /** A tall beam: brightest at the top, soft on both sides. */
  function raySprite(rgb: string): HTMLCanvasElement {
    const c = document.createElement("canvas");
    c.width = 64;
    c.height = 512;
    const g = c.getContext("2d")!;
    const across = g.createLinearGradient(0, 0, c.width, 0);
    across.addColorStop(0, `rgba(${rgb}, 0)`);
    across.addColorStop(0.5, `rgba(${rgb}, 1)`);
    across.addColorStop(1, `rgba(${rgb}, 0)`);
    g.fillStyle = across;
    g.fillRect(0, 0, c.width, c.height);
    // Fade along the length.
    g.globalCompositeOperation = "destination-in";
    const down = g.createLinearGradient(0, 0, 0, c.height);
    down.addColorStop(0, "rgba(0,0,0,1)");
    down.addColorStop(0.6, "rgba(0,0,0,0.35)");
    down.addColorStop(1, "rgba(0,0,0,0)");
    g.fillStyle = down;
    g.fillRect(0, 0, c.width, c.height);
    return c;
  }

  function dotSprite(rgb: string): HTMLCanvasElement {
    const c = document.createElement("canvas");
    c.width = c.height = 32;
    const g = c.getContext("2d")!;
    const r = g.createRadialGradient(16, 16, 0, 16, 16, 16);
    r.addColorStop(0, `rgba(255, 255, 255, 1)`);
    r.addColorStop(0.15, `rgba(${rgb}, 0.9)`);
    r.addColorStop(1, `rgba(${rgb}, 0)`);
    g.fillStyle = r;
    g.fillRect(0, 0, 32, 32);
    return c;
  }

  onMount(() => {
    const cv = canvas!;
    const ctx = cv.getContext("2d")!;
    const rayImg = raySprite(cssRgb("--ocean-ray", "#a9c8ff"));
    const dotImg = dotSprite(cssRgb("--ocean-glow", "#8fb6ff"));
    const still = matchMedia("(prefers-reduced-motion: reduce)").matches;

    let w = 0;
    let h = 0;
    const rays: Ray[] = Array.from({ length: RAYS }, (_, i) => ({
      x: (i + rand(0.2, 0.8)) / RAYS,
      width: rand(60, 170),
      angle: rand(-0.32, -0.12),
      sway: rand(0.015, 0.035),
      speed: rand(0.00008, 0.00018),
      phase: rand(0, Math.PI * 2),
      alpha: rand(0.03, 0.07),
    }));
    let dots: Dot[] = [];
    const newDot = (anywhere: boolean): Dot => ({
      x: rand(0, w),
      y: anywhere ? rand(0, h) : h + 10,
      r: rand(1, 3.2),
      vy: rand(0.004, 0.014), // px per ms: barely moving
      wobble: rand(4, 14),
      phase: rand(0, Math.PI * 2),
      alpha: rand(0.2, 0.6),
      twinkle: rand(0.0005, 0.0015),
    });

    function resize() {
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      w = cv.clientWidth;
      h = cv.clientHeight;
      cv.width = Math.round(w * dpr);
      cv.height = Math.round(h * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      dots = Array.from({ length: DOTS }, () => newDot(true));
      draw(performance.now(), 0);
    }

    function draw(t: number, dt: number) {
      ctx.clearRect(0, 0, w, h);
      ctx.globalCompositeOperation = "lighter";
      for (const r of rays) {
        // Slow sway plus a gentle shimmer in brightness (caustics).
        const a = r.angle + Math.sin(t * r.speed + r.phase) * r.sway;
        const shimmer = 0.75 + 0.25 * Math.sin(t * r.speed * 7 + r.phase * 3);
        ctx.save();
        ctx.translate(r.x * w, -40);
        ctx.rotate(a);
        ctx.globalAlpha = r.alpha * shimmer;
        ctx.drawImage(rayImg, -r.width / 2, 0, r.width, h * 1.3);
        ctx.restore();
      }
      for (const d of dots) {
        d.y -= d.vy * dt;
        if (d.y < -10) Object.assign(d, newDot(false));
        const x = d.x + Math.sin(t * 0.0004 + d.phase) * d.wobble;
        ctx.globalAlpha = d.alpha * (0.6 + 0.4 * Math.sin(t * d.twinkle + d.phase));
        const s = d.r * 6;
        ctx.drawImage(dotImg, x - s / 2, d.y - s / 2, s, s);
      }
      ctx.globalAlpha = 1;
      ctx.globalCompositeOperation = "source-over";
    }

    const ro = new ResizeObserver(resize);
    ro.observe(cv);
    resize();
    if (still) return () => ro.disconnect();

    let raf = 0;
    let last = performance.now();
    function frame(now: number) {
      raf = requestAnimationFrame(frame);
      const dt = now - last;
      if (dt < 1000 / FPS) return;
      last = now;
      draw(now, Math.min(dt, 100));
    }
    const onVisibility = () => {
      cancelAnimationFrame(raf);
      if (document.visibilityState === "visible") {
        last = performance.now();
        raf = requestAnimationFrame(frame);
      }
    };
    document.addEventListener("visibilitychange", onVisibility);
    raf = requestAnimationFrame(frame);
    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("visibilitychange", onVisibility);
      ro.disconnect();
    };
  });
</script>

<div class="ocean" aria-hidden="true">
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  /* From the very top of the window (behind the header) down to just below
     the search field, where it has faded into the page. */
  .ocean {
    position: absolute;
    left: 0;
    right: 0;
    top: calc(-1 * (var(--header-h) + 20px));
    height: calc(var(--header-h) + 20px + 4vh + var(--control-h-lg) + 260px);
    pointer-events: none;
    z-index: -1;
    /* A soft pool of light at top centre over muted depths. The many stops
       ease each fade out, so there's no visible edge against the page. */
    background:
      radial-gradient(48% 85% at 50% 0%, var(--ocean-1) 0%,
        color-mix(in srgb, var(--ocean-1) 55%, transparent) 30%,
        color-mix(in srgb, var(--ocean-1) 20%, transparent) 62%, transparent 100%),
      linear-gradient(to bottom, var(--ocean-2) 0%,
        color-mix(in srgb, var(--ocean-3) 70%, var(--ocean-2)) 22%, var(--ocean-3) 40%,
        color-mix(in srgb, var(--ocean-3) 55%, var(--bg)) 58%,
        color-mix(in srgb, var(--ocean-3) 18%, var(--bg)) 74%, var(--bg) 90%);
  }
  canvas {
    width: 100%;
    height: 100%;
    display: block;
    /* Rays and dots dim towards the sides and bottom along with the light. */
    mask-image: radial-gradient(70% 90% at 50% 0%, #000 0%, #0009 45%, #0003 75%, transparent 100%);
  }
</style>
