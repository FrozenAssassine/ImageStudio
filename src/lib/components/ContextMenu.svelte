<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api } from "../api";
  import { app, targetIds, setFlag, setRating, setLabel, LABELS, photoById, reloadAll, toast, recipeOf as fujiRecipe, rotateSelected } from "../state.svelte";
  import { pasteSettings, copySettingsOf, resetSettings, applyJpegLooks, removeGrainWhereApplied, switchSources, dev } from "../develop/dev.svelte";

  let el = $state<HTMLDivElement>();
  const ids = $derived(targetIds());
  const n = $derived(ids.length);
  const cur = $derived(photoById(app.currentId));

  // keep the menu on screen
  let pos = $state({ x: 0, y: 0 });
  $effect(() => {
    if (!app.ctx || !el) return;
    const r = el.getBoundingClientRect();
    pos = {
      x: Math.min(app.ctx.x, window.innerWidth - r.width - 4),
      y: Math.min(app.ctx.y, window.innerHeight - r.height - 4),
    };
  });

  function close() {
    app.ctx = null;
  }
  async function run(fn: () => unknown) {
    close();
    await fn();
  }
  async function remove() {
    const ok = await ask(`${n} Foto(s) aus der Library entfernen?\nDie Dateien auf der Festplatte bleiben erhalten.`, {
      title: "Aus Library entfernen",
      kind: "warning",
    });
    if (ok) {
      await api.removePhotos(ids);
      await reloadAll();
      toast(`${n} Foto(s) entfernt`);
    }
  }
  const suffix = $derived(n > 1 ? ` (${n})` : "");
  const sel = $derived(ids.map((i) => photoById(i)).filter((p) => !!p));
  const grainCount = $derived(sel.filter((p) => !p!.isRaw && fujiRecipe(p)?.grain).length);
  const rawPairs = $derived(sel.filter((p) => p!.sidecar && p!.isRaw).length);
  const jpegPairs = $derived(sel.filter((p) => p!.sidecar && !p!.isRaw).length);
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && close()} />

{#if app.ctx}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div class="veil" onclick={close} oncontextmenu={(e) => { e.preventDefault(); close(); }}></div>
  <div class="menu" bind:this={el} style:left="{pos.x || app.ctx.x}px" style:top="{pos.y || app.ctx.y}px">
    <button onclick={() => run(() => { app.module = "develop"; })}>Im Entwickeln-Modul öffnen <span class="k">D</span></button>
    <div class="sep"></div>
    <button onclick={() => run(() => cur && copySettingsOf(cur.id))}>Einstellungen kopieren <span class="k">Strg+C</span></button>
    <button disabled={!app.clipboard} onclick={() => run(() => pasteSettings(ids))}>Einstellungen einfügen{suffix} <span class="k">Strg+V</span></button>
    <button onclick={() => run(() => resetSettings(ids))}>Entwicklung zurücksetzen{suffix}</button>
    <button onclick={() => run(() => rotateSelected(false))}>90° gegen Uhrzeigersinn drehen <span class="k">[</span></button>
    <button onclick={() => run(() => rotateSelected(true))}>90° im Uhrzeigersinn drehen <span class="k">]</span></button>
    <button onclick={() => run(() => applyJpegLooks(ids))}>Kamera-JPEG-Farben übernehmen{suffix}</button>
    <button disabled={!grainCount} onclick={() => run(() => removeGrainWhereApplied(ids))}>
      Körnung entfernen (KI) <span class="k">{grainCount} mit Körnung</span>
    </button>
    <button onclick={() => run(() => { dev.modelsOpen = true; })}>KI-Modelle verwalten…</button>
    {#if rawPairs || jpegPairs}
      <div class="sep"></div>
      {#if rawPairs}<button onclick={() => run(() => switchSources(ids, false))}>Auf JPEG umschalten ({rawPairs})</button>{/if}
      {#if jpegPairs}<button onclick={() => run(() => switchSources(ids, true))}>Auf RAW umschalten ({jpegPairs})</button>{/if}
    {/if}
    <div class="sep"></div>
    <button onclick={() => run(() => { app.exportOpen = true; })}>Exportieren{suffix}… <span class="k">Strg+Shift+E</span></button>
    <div class="sep"></div>
    <div class="row-items">
      <button title="Pick (P)" onclick={() => run(() => setFlag(ids, 1))}>⚑ Pick</button>
      <button title="Ablehnen (X)" onclick={() => run(() => setFlag(ids, -1))}>✕ Ablehnen</button>
      <button title="Markierung entfernen (U)" onclick={() => run(() => setFlag(ids, 0))}>○</button>
    </div>
    <div class="row-items">
      {#each [0, 1, 2, 3, 4, 5] as s}
        <button class="star" title="{s} Sterne" onclick={() => run(() => setRating(ids, s))}>{s === 0 ? "–" : s + "★"}</button>
      {/each}
    </div>
    <div class="row-items">
      {#each LABELS as l}
        <button class="dot" style:background={l.color} title={l.name} aria-label={l.name} onclick={() => run(() => setLabel(ids, l.id))}></button>
      {/each}
    </div>
    <div class="sep"></div>
    <button disabled={!cur} onclick={() => run(() => cur && api.reveal(cur.path))}>Im Explorer zeigen</button>
    <button class="danger" onclick={() => run(remove)}>Aus Library entfernen{suffix}…</button>
  </div>
{/if}

<style>
  .veil {
    position: fixed;
    inset: 0;
    z-index: 90;
  }
  .menu {
    position: fixed;
    z-index: 91;
    min-width: 240px;
    background: var(--panel);
    border: 1px solid #38383c;
    border-radius: 4px;
    padding: 4px;
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.55);
    display: flex;
    flex-direction: column;
  }
  .menu > button {
    display: flex;
    justify-content: space-between;
    gap: 20px;
    text-align: left;
    background: transparent;
    padding: 4px 10px;
  }
  .menu > button:hover:not(:disabled) {
    background: var(--sel);
  }
  .k {
    color: var(--dim);
    font-size: 11px;
  }
  .sep {
    height: 1px;
    background: var(--line);
    margin: 4px 2px;
  }
  .row-items {
    display: flex;
    gap: 2px;
    padding: 2px 6px;
  }
  .row-items button {
    background: transparent;
    padding: 2px 7px;
  }
  .row-items button:hover {
    background: var(--sel);
  }
  .star {
    font-size: 11px;
  }
  .dot {
    width: 13px;
    height: 13px;
    padding: 0 !important;
    border-radius: 50%;
    margin: 3px 4px;
    opacity: 0.75;
  }
  .dot:hover {
    opacity: 1;
  }
  .danger:hover {
    color: #e58a84;
  }
</style>
