<script lang="ts">
  // The one way to ask for a title: "Request", or where the request stands.
  import Check from "@lucide/svelte/icons/check";
  import Clock from "@lucide/svelte/icons/clock";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Plus from "@lucide/svelte/icons/plus";
  import X from "@lucide/svelte/icons/x";
  import { onMount } from "svelte";
  import { access } from "../lib/access.svelte";
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import type { RequestOptions, TitleRequest } from "../lib/types";
  import RequestDialog from "./RequestDialog.svelte";

  let { mediaType, tmdbId, title, value, autofocus = false, onchange }: {
    mediaType: "movie" | "tv";
    tmdbId: number;
    title: string;
    value: TitleRequest;
    autofocus?: boolean;
    onchange: (value: TitleRequest) => void;
  } = $props();

  let busy = $state(false);
  let picking = $state(false);

  const request = $derived(value.request);
  const allowed = $derived(access.canRequest(mediaType));
  const choose = $derived(!!access.seerr?.chooseOptions);
  const percent = $derived(request.progress != null ? Math.round(request.progress * 100) : null);

  /** What can't be asked for, or has been already. */
  const status = $derived.by(() => {
    switch (request.state) {
      case "pending": return "Waiting for approval";
      case "approved": return percent != null ? `Downloading ${percent}%` : "Approved";
      case "partial": return "Partly in your library";
      case "available": return "Available";
      case "failed": return "Request failed";
      case "declined": return "Declined";
      default: return null;
    }
  });
  const label = $derived.by(() => {
    if (request.state === "declined") return "Declined · Request again";
    if (mediaType === "tv") return request.state === "none" ? "Request" : "Request more seasons";
    return "Request";
  });

  // Follow an open request while the page is up.
  onMount(() => {
    const timer = setInterval(() => {
      if (document.visibilityState === "visible" && ["pending", "approved"].includes(value.request.state)) void refresh();
    }, 30_000);
    return () => clearInterval(timer);
  });

  async function refresh() {
    try {
      onchange(await api.requestState(mediaType, tmdbId));
    } catch {
      // keep what's shown
    }
  }

  function start() {
    // A movie without choices to make is requested at once.
    if (mediaType === "tv" || choose) picking = true;
    else void send(null, null);
  }

  async function send(seasons: number[] | null, options: RequestOptions | null) {
    picking = false;
    busy = true;
    try {
      const next = await api.requestMedia(mediaType, tmdbId, seasons, options);
      onchange(next);
      toast.show(next.request.state === "pending" ? `Requested “${title}”: waiting for approval` : `Requested “${title}”`, 3000);
    } catch (e) {
      toast.show(errorText(e));
      void refresh();
    } finally {
      busy = false;
    }
  }

  async function cancel() {
    if (request.cancelId == null) return;
    busy = true;
    try {
      await api.cancelRequest(request.cancelId);
      toast.show("Request cancelled", 2500);
      await refresh();
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      busy = false;
    }
  }
</script>

{#if request.requestable && allowed}
  <button class="primary" data-autofocus={autofocus || undefined} disabled={busy} onclick={start}>
    {#if busy}<LoaderCircle class="spin" size={18} />{:else}<Plus size={18} />{/if}
    {label}
  </button>
{/if}
{#if status && !(request.state === "declined" && request.requestable && allowed)}
  <span class="chip" class:ok={request.state === "available"} class:err={request.state === "failed" || request.state === "declined"} class:warn={request.state === "pending"}>
    {#if request.state === "available"}<Check size={14} />{:else}<Clock size={14} />{/if}
    {status}
  </span>
{/if}
{#if request.cancelId != null}
  <button class="ghost" disabled={busy} onclick={cancel}><X size={18} /> Cancel request</button>
{/if}
{#if !allowed && request.state === "none"}
  <span class="dim">Your account can't request {mediaType === "movie" ? "movies" : "shows"}.</span>
{/if}

{#if picking}
  <RequestDialog
    {mediaType}
    {title}
    seasons={value.seasons}
    chooseOptions={choose}
    onclose={() => (picking = false)}
    onsubmit={send}
  />
{/if}

<style>
  button { display: inline-flex; align-items: center; gap: 6px; }
  .chip { display: inline-flex; align-items: center; gap: 6px; }
</style>
