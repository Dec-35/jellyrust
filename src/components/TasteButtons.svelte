<script lang="ts">
  // Thumbs up ("more like this") / down ("not interested") for a title.
  // Pressing the active one again clears it.
  import ThumbsDown from "@lucide/svelte/icons/thumbs-down";
  import ThumbsUp from "@lucide/svelte/icons/thumbs-up";
  import { api } from "../lib/api";
  import { taste, type Opinion } from "../lib/taste.svelte";
  import { toast } from "../lib/toast.svelte";

  let { mediaType, tmdbId, title }: { mediaType: "movie" | "tv"; tmdbId: number; title: string } = $props();

  let opinion = $state<Opinion | null>(null);

  $effect(() => {
    const [m, id] = [mediaType, tmdbId];
    opinion = null;
    api.getOpinion(m, id).then(
      (o) => m === mediaType && id === tmdbId && (opinion = o),
      () => {},
    );
  });

  async function pick(o: Opinion) {
    const next = opinion === o ? null : o;
    if (!(await taste.set(mediaType, tmdbId, title, next))) return;
    opinion = next;
    toast.show(
      next === "like"
        ? `You'll see more like “${title}”`
        : next === "dislike"
          ? `Titles like “${title}” won't drive suggestions`
          : "Cleared",
      2500,
    );
  }
</script>

<div class="taste" role="group" aria-label="Your opinion">
  <button
    class="icon-btn"
    class:on={opinion === "like"}
    aria-pressed={opinion === "like"}
    onclick={() => pick("like")}
    aria-label="More like this"
    title="More like this"
  >
    <ThumbsUp size={18} fill={opinion === "like" ? "currentColor" : "none"} />
  </button>
  <button
    class="icon-btn"
    class:on={opinion === "dislike"}
    aria-pressed={opinion === "dislike"}
    onclick={() => pick("dislike")}
    aria-label="Not interested"
    title="Not interested"
  >
    <ThumbsDown size={18} fill={opinion === "dislike" ? "currentColor" : "none"} />
  </button>
</div>

<style>
  .taste { display: inline-flex; gap: var(--sp-1); }
  .on { color: var(--text); background: var(--bg-hover); }
</style>
