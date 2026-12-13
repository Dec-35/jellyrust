<script lang="ts">
  // The Seerr server: found on its own for most setups; here to change it,
  // turn it off, or sign in when Quick Connect can't.
  import { onMount } from "svelte";
  import { access } from "../lib/access.svelte";
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";

  let url = $state("");
  let password = $state("");
  let busy = $state(false);

  const seerr = $derived(access.seerr);
  const off = $derived(seerr?.customUrl === "");

  onMount(() => {
    void access.load().then(() => (url = access.seerr?.customUrl ?? ""));
  });

  async function run(f: () => Promise<void>) {
    busy = true;
    try {
      await f();
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      await access.load();
      url = access.seerr?.customUrl ?? "";
      busy = false;
    }
  }

  const save = (value: string | null) => run(() => api.setRequestsUrl(value));
  const signIn = () =>
    run(async () => {
      await api.seerrSignIn(password);
      password = "";
    });
</script>

<section>
  <h2>Requests</h2>
  <p class="dim small note">
    A Seerr server lets you find movies and shows that aren't in your library and request them. You sign in with your
    Jellyfin account.
  </p>
  {#if !seerr}
    <p class="dim small">Checking…</p>
  {:else}
    <div class="row">
      <span>Status</span>
      {#if seerr.state === "ready"}
        <span class="status-ok">Connected</span>
        <span class="dim small">{seerr.url}</span>
      {:else}
        <span class="status-warn">
          {seerr.state === "none" && !seerr.defaultUrl
            ? "Enter your Seerr address: it's only found automatically for an https Jellyfin domain."
            : seerr.message}
        </span>
      {/if}
    </div>
    {#if seerr.state === "password"}
      <div class="row">
        <span>Jellyfin password</span>
        <input
          class="wide"
          type="password"
          bind:value={password}
          autocomplete="off"
          onkeydown={(e) => e.key === "Enter" && password && signIn()}
        />
        <button class="primary" onclick={signIn} disabled={busy || !password}>Sign in</button>
      </div>
      <p class="dim small">Sent to {seerr.customUrl || seerr.defaultUrl} once, and not saved.</p>
    {/if}
    <div class="row">
      <span>Address</span>
      <input
        class="wide"
        placeholder={seerr.defaultUrl ?? "https://requests.example.com"}
        bind:value={url}
        autocomplete="off"
        spellcheck="false"
        onkeydown={(e) => e.key === "Enter" && save(url.trim() || null)}
      />
      <button onclick={() => save(url.trim() || null)} disabled={busy}>Save</button>
      {#if off}
        <button onclick={() => save(null)} disabled={busy}>Turn on</button>
      {:else}
        <button class="ghost" onclick={() => save("")} disabled={busy}>Turn off</button>
      {/if}
    </div>
  {/if}
</section>

<style>
  section { margin-bottom: 36px; }
  h2 { font-size: var(--fs-lg); margin: 0 0 var(--sp-2); }
  .small { font-size: var(--fs-sm); }
  .note { max-width: 70ch; margin: var(--sp-1) 0 var(--sp-3); }
  .row { display: flex; align-items: center; flex-wrap: wrap; gap: 10px 16px; min-height: 48px; }
  .row > span:first-child { width: 200px; color: var(--text-dim); }
  .wide { width: 360px; max-width: 100%; }
</style>
