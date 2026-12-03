<script lang="ts">
  import { app, mergeImports, fmtDate, baseName } from "../state.svelte";
  import type { ImportRow } from "../api";

  const source = $derived(app.mergeImportSource);
  const candidates = $derived(
    source ? app.imports.filter((i) => i.id !== source.id) : []
  );

  let targetId = $state<number | null>(null);

  // Auto-select candidate with matching source folder, or the most recent candidate
  $effect(() => {
    if (source && candidates.length > 0) {
      const match = candidates.find((c) => c.source === source.source);
      targetId = match ? match.id : candidates[0].id;
    } else {
      targetId = null;
    }
  });

  function close() {
    app.mergeDialogOpen = false;
    app.mergeImportSource = null;
  }

  async function handleMerge() {
    if (!source || targetId == null) return;
    const sid = source.id;
    const tid = targetId;
    close();
    await mergeImports(sid, tid);
  }
</script>

{#if app.mergeDialogOpen && source}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="backdrop" onclick={close}>
    <div class="dialog" onclick={(e) => e.stopPropagation()}>
      <h3>Importe kombinieren</h3>
      <p class="muted">
        Führe diesen Import mit einem anderen Import zusammen. Alle Fotos werden dem Ziel-Import zugeordnet.
      </p>

      <div class="card source-card">
        <div class="lab">Quell-Import (wird integriert):</div>
        <div class="val font-bold">
          {fmtDate(source.startedAt)} · {source.count} Fotos
        </div>
        <div class="path dim ellip" title={source.source}>{source.source}</div>
      </div>

      {#if candidates.length === 0}
        <div class="empty">Keine weiteren Importe zum Zusammenführen vorhanden.</div>
      {:else}
        <div class="field">
          <label for="target-import">Ziel-Import:</label>
          <select id="target-import" bind:value={targetId}>
            {#each candidates as c}
              {@const isSame = c.source === source.source}
              <option value={c.id}>
                {fmtDate(c.startedAt)} ({c.count} Fotos) — {baseName(c.source)}{isSame ? " ★ [Gleicher Ordner]" : ""}
              </option>
            {/each}
          </select>
        </div>
      {/if}

      <div class="actions">
        <button class="ghost" onclick={close}>Abbrechen</button>
        <button class="primary" disabled={targetId == null} onclick={handleMerge}>
          Zusammenführen
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.65);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 100;
  }
  .dialog {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 20px 24px;
    width: 480px;
    max-width: 90vw;
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.5);
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  h3 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }
  .muted {
    font-size: 12.5px;
    color: var(--text-2);
    margin: 0;
    line-height: 1.4;
  }
  .card {
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 10px 12px;
  }
  .lab {
    font-size: 11px;
    color: var(--text-2);
    text-transform: uppercase;
    letter-spacing: 0.5px;
    margin-bottom: 2px;
  }
  .val {
    font-size: 13.5px;
  }
  .font-bold {
    font-weight: 600;
  }
  .path {
    font-size: 11.5px;
    margin-top: 2px;
  }
  .dim {
    color: var(--text-3);
  }
  .ellip {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  label {
    font-size: 12px;
    font-weight: 500;
  }
  select {
    padding: 6px 8px;
    background: var(--bg);
    border: 1px solid var(--line);
    color: var(--text);
    border-radius: 4px;
    font-size: 12.5px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 6px;
  }
  .empty {
    font-size: 12px;
    color: var(--text-3);
    padding: 8px 0;
  }
</style>
