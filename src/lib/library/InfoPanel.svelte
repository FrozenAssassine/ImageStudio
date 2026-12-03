<script lang="ts">
  import { api } from "../api";
  import { app, photoById, setFlag, setRating, setLabel, targetIds, LABELS, fmtDate, fmtBytes, recipeOf, toast } from "../state.svelte";
  import { pasteSettings } from "../develop/dev.svelte";
  import Panel from "../components/Panel.svelte";

  const photo = $derived(photoById(app.currentId));
  const n = $derived(targetIds().length);
  const recipe = $derived(recipeOf(photo));
  function copyRecipe() {
    if (!recipe) return;
    navigator.clipboard.writeText(recipe.entries.map(([k, v]) => `${k}: ${v}`).join("\n"));
    toast("Rezept kopiert");
  }
</script>

<div class="info scroll">
  {#if photo}
    <Panel title="Markierung" id="lib-flag">
      <div class="row gap">
        <button class:on={photo.flag === 1} onclick={() => setFlag(targetIds(), photo.flag === 1 ? 0 : 1)} title="Pick (P)">⚑ Pick</button>
        <button class:on={photo.flag === -1} onclick={() => setFlag(targetIds(), photo.flag === -1 ? 0 : -1)} title="Ablehnen (X)">✕ Ablehnen</button>
      </div>
      <div class="row gap stars">
        {#each [1, 2, 3, 4, 5] as s}
          <button class="ghost star" class:lit={photo.rating >= s} onclick={() => setRating(targetIds(), photo.rating === s ? 0 : s)}>★</button>
        {/each}
      </div>
      <div class="row gap">
        {#each LABELS as l}
          <button
            class="dot"
            class:on={photo.label === l.id}
            style:background={l.color}
            title="{l.name}{l.key ? ` (${l.key})` : ''}"
            aria-label={l.name}
            onclick={() => setLabel(targetIds(), l.id)}
          ></button>
        {/each}
      </div>
      {#if n > 1}<div class="muted small">Gilt für {n} ausgewählte Fotos</div>{/if}
    </Panel>

    <Panel title="Metadaten" id="lib-meta">
      <dl>
        <dt>Datei</dt><dd title={photo.path}>{photo.filename}</dd>
        {#if photo.sidecar}<dt>JPEG</dt><dd>gekoppelt</dd>{/if}
        <dt>Aufnahme</dt><dd>{fmtDate(photo.captureTime)}</dd>
        <dt>Kamera</dt><dd>{[photo.make, photo.model].filter(Boolean).join(" ") || "–"}</dd>
        <dt>Objektiv</dt><dd>{photo.lens ?? "–"}</dd>
        <dt>Belichtung</dt>
        <dd>
          {photo.shutter ?? "–"} · f/{photo.aperture?.toFixed(1) ?? "–"} · ISO {photo.iso ?? "–"}
        </dd>
        <dt>Brennweite</dt><dd>{photo.focal ? `${Math.round(photo.focal)} mm` : "–"}</dd>
        {#if photo.filmSim}<dt>Filmsimulation</dt><dd>{photo.filmSim}</dd>{/if}
        <dt>Abmessungen</dt><dd>{photo.width && photo.height ? `${photo.width} × ${photo.height}` : "–"}</dd>
        <dt>Größe</dt><dd>{fmtBytes(photo.fileSize)}</dd>
        <dt>Ordner</dt><dd class="path" title={photo.folder}>{photo.folder}</dd>
      </dl>
      <button class="full" onclick={() => api.reveal(photo.path)}>Im Explorer zeigen</button>
    </Panel>

    {#if recipe}
      <Panel title="Fujifilm-Rezept" id="lib-recipe">
        {#snippet actions()}
          <button class="ghost tiny" title="Als Text kopieren" onclick={copyRecipe}>Kopieren</button>
        {/snippet}
        <dl>
          {#each recipe.entries as [k, v]}
            <dt>{k}</dt><dd class:hl={k === "Körnung" && recipe.grain}>{v}</dd>
          {/each}
        </dl>
      </Panel>
    {/if}

    <Panel title="Entwicklung" id="lib-dev">
      <div class="col">
        <button onclick={() => (app.module = "develop")}>Im Entwickeln-Modul öffnen <span class="kbd">D</span></button>
        <button disabled={!app.clipboard} onclick={() => pasteSettings(targetIds())}>
          Einstellungen einfügen{n > 1 ? ` (${n})` : ""} <span class="kbd">Strg+V</span>
        </button>
        <span class="muted small">Strg+C kopiert die Einstellungen des aktuellen Fotos.</span>
      </div>
    </Panel>
  {:else}
    <div class="muted pad">Kein Foto ausgewählt</div>
  {/if}
</div>

<style>
  .info {
    flex: 1;
  }
  .gap {
    gap: 4px;
    margin-bottom: 6px;
  }
  .star {
    padding: 0 3px;
    font-size: 15px;
    color: var(--dim);
  }
  .star.lit {
    color: var(--hi);
  }
  .dot {
    width: 14px;
    height: 14px;
    padding: 0;
    border-radius: 50%;
    opacity: 0.5;
  }
  .dot.on,
  .dot:hover {
    opacity: 1;
    box-shadow: 0 0 0 2px var(--panel), 0 0 0 3px #999;
  }
  dl {
    display: grid;
    grid-template-columns: 90px 1fr;
    gap: 3px 8px;
    margin: 0 0 8px;
  }
  dt {
    color: var(--dim);
  }
  dd {
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  dd.hl {
    color: var(--hi);
  }
  .path {
    white-space: normal;
    word-break: break-all;
    color: var(--text-2);
    font-size: 11px;
  }
  .full {
    width: 100%;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .col button {
    text-align: left;
  }
  .small {
    font-size: 11px;
  }
  .pad {
    padding: 14px;
  }
</style>
