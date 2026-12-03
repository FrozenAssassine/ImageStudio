<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type PhotoRow } from "../api";
  import { app, photoById, targetIds, toast } from "../state.svelte";
  import { parseEdits } from "../edits";
  import { Renderer } from "../gl/renderer";
  import { flushThumb, recipeOf, prepareExtras } from "../develop/dev.svelte";

  let { visible }: { visible: PhotoRow[] } = $props();

  const saved = (() => {
    try {
      return JSON.parse(localStorage.getItem("export.opts") ?? "{}");
    } catch {
      return {};
    }
  })();

  let scope = $state<"selection" | "picks" | "visible">("selection");
  let folder = $state<string>(saved.folder ?? "");
  let format = $state<"jpeg" | "png" | "tiff">(saved.format ?? "jpeg");
  let quality = $state<number>(saved.quality ?? 90);
  let resize = $state<boolean>(saved.resize ?? false);
  let longEdge = $state<number>(saved.longEdge ?? 2048);
  let naming = $state<"original" | "custom">(saved.naming ?? "original");
  let customName = $state<string>(saved.customName ?? "Export");
  let suffix = $state<string>(saved.suffix ?? "");
  let running = $state(false);
  let progress = $state({ done: 0, total: 0, current: "" });
  let error = $state("");
  let cancel = false;

  const ids = $derived.by(() => {
    if (scope === "picks") return visible.filter((p) => p.flag === 1).map((p) => p.id);
    if (scope === "visible") return visible.map((p) => p.id);
    return targetIds();
  });

  async function pickFolder() {
    const d = await open({ directory: true, title: "Exportordner wählen" });
    if (d && !Array.isArray(d)) folder = d;
  }

  async function run() {
    localStorage.setItem(
      "export.opts",
      JSON.stringify({ folder, format, quality, resize, longEdge, naming, customName, suffix }),
    );
    await flushThumb();
    running = true;
    cancel = false;
    error = "";
    const list = [...ids];
    progress = { done: 0, total: list.length, current: "" };
    const token = await api.exportBegin({
      folder,
      format,
      quality,
      longEdge: resize ? longEdge : 0,
      name: "x",
      overwrite: false,
    });
    const canvas = new OffscreenCanvas(16, 16);
    let r: Renderer | null = null;
    let lastPath = "";
    try {
      r = new Renderer(canvas);
      for (let k = 0; k < list.length; k++) {
        if (cancel) break;
        const id = list[k];
        const p = photoById(id);
        if (!p) continue;
        progress.current = p.filename;
        const edits = parseEdits(await api.getEdits(id), p.isRaw);
        const recipe = recipeOf(edits);
        const info = await api.developLoad(id, 0, recipe);
        const buf = await api.developPixels(id, 0, true, recipe);
        const full = { ...info, width: info.fullWidth, height: info.fullHeight };
        r.setImage(full, full.width, full.height, new Uint16Array(buf));
        await prepareExtras(r, id, edits);
        r.setEdits(edits);
        // render at most at the target size (plus margin for a good downscale)
        const max = resize ? Math.min(longEdge * 2, 1 << 15) : 1 << 15;
        const { w, h, data } = r.renderPixels(max);
        const stem = p.filename.replace(/\.[^.]+$/, "");
        const name =
          naming === "custom" ? `${customName}-${String(k + 1).padStart(3, "0")}` : `${stem}${suffix}`;
        lastPath = await api.exportWrite(token, id, w, h, name, data);
        progress.done = k + 1;
      }
      toast(cancel ? "Export abgebrochen" : `${progress.done} Foto(s) exportiert`);
      if (lastPath && !cancel) api.reveal(lastPath);
      app.exportOpen = false;
    } catch (e) {
      error = String(e);
    } finally {
      r?.dispose();
      running = false;
      api.exportEnd(token);
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onclick={() => !running && (app.exportOpen = false)}>
  <div class="dialog" onclick={(e) => e.stopPropagation()}>
    <h2>Exportieren</h2>

    <div class="field">
      <span class="lab">Fotos</span>
      <select bind:value={scope} disabled={running}>
        <option value="selection">Auswahl ({targetIds().length})</option>
        <option value="picks">Alle Picks in der Ansicht ({visible.filter((p) => p.flag === 1).length})</option>
        <option value="visible">Alle in der Ansicht ({visible.length})</option>
      </select>
    </div>

    <div class="field">
      <span class="lab">Zielordner</span>
      <div class="row">
        <input class="grow" readonly value={folder} placeholder="Ordner wählen…" />
        <button onclick={pickFolder} disabled={running}>Durchsuchen…</button>
      </div>
    </div>

    <div class="cols">
      <div class="field">
        <span class="lab">Format</span>
        <select bind:value={format} disabled={running}>
          <option value="jpeg">JPEG</option>
          <option value="png">PNG</option>
          <option value="tiff">TIFF (8 Bit)</option>
        </select>
      </div>
      {#if format === "jpeg"}
        <div class="field">
          <span class="lab">Qualität: {quality}</span>
          <input type="range" min="50" max="100" bind:value={quality} disabled={running} />
        </div>
      {/if}
    </div>

    <div class="field">
      <span class="lab">Größe</span>
      <label><input type="checkbox" bind:checked={resize} disabled={running} /> Lange Kante begrenzen auf</label>
      {#if resize}
        <div class="row">
          <input type="number" bind:value={longEdge} min="256" max="20000" step="1" style="width:90px" disabled={running} /> px
          {#each [1080, 2048, 3840] as v}
            <button class="ghost" onclick={() => (longEdge = v)}>{v}</button>
          {/each}
        </div>
      {/if}
    </div>

    <div class="field">
      <span class="lab">Dateiname</span>
      <div class="row">
        <select bind:value={naming} disabled={running}>
          <option value="original">Originalname</option>
          <option value="custom">Eigener Name + Nummer</option>
        </select>
        {#if naming === "custom"}
          <input bind:value={customName} disabled={running} />
        {:else}
          <input bind:value={suffix} placeholder="Suffix (optional)" disabled={running} />
        {/if}
      </div>
    </div>

    {#if running}
      <div class="progress">
        <div class="bar" style:width="{(progress.done / Math.max(1, progress.total)) * 100}%"></div>
      </div>
      <div class="muted">{progress.done} / {progress.total} · {progress.current}</div>
    {/if}
    {#if error}<div class="err">{error}</div>{/if}

    <div class="actions">
      {#if running}
        <button onclick={() => (cancel = true)}>Abbrechen</button>
      {:else}
        <button class="ghost" onclick={() => (app.exportOpen = false)}>Schließen</button>
        <button class="primary" disabled={!folder || !ids.length} onclick={run}>Exportieren ({ids.length})</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 80;
  }
  .dialog {
    width: 520px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 16px 18px;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.6);
  }
  h2 {
    margin: 0 0 14px;
    font-size: 14px;
    font-weight: 600;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-bottom: 12px;
    flex: 1;
  }
  .cols {
    display: flex;
    gap: 16px;
  }
  .lab {
    color: var(--dim);
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  label {
    display: flex;
    align-items: center;
  }
  .progress {
    height: 4px;
    background: var(--bg-2);
    border-radius: 2px;
    overflow: hidden;
    margin-bottom: 6px;
  }
  .bar {
    height: 100%;
    background: #bbb;
  }
  .err {
    color: var(--danger);
    margin-top: 8px;
    white-space: pre-wrap;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 14px;
  }
</style>
