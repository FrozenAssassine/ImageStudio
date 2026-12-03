<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { api, type ModelInfo } from "../api";
  import { dev } from "../develop/dev.svelte";

  let models = $state<ModelInfo[]>([]);
  let device = $state("");
  let progress = $state<Record<string, { done: number; total: number; error?: string }>>({});

  async function refresh() {
    models = await api.aiModels();
    const d = await api.aiDevice();
    device = d.provider;
  }

  onMount(() => {
    refresh();
    const un = listen<{ id: string; done: number; total: number; finished: boolean; error: string | null }>("ai-download", (e) => {
      const p = e.payload;
      if (p.finished) {
        if (p.error) progress[p.id] = { done: 0, total: 0, error: p.error };
        else delete progress[p.id];
        refresh();
      } else progress[p.id] = { done: p.done, total: p.total };
    });
    return () => {
      un.then((f) => f());
    };
  });

  function download(ids: string[]) {
    for (const id of ids) progress[id] = { done: 0, total: 1 };
    api.aiDownload(ids);
  }
  const missing = $derived(models.filter((m) => !m.installed).map((m) => m.id));
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onclick={() => (dev.modelsOpen = false)}>
  <div class="dialog" onclick={(e) => e.stopPropagation()}>
    <h2>KI-Modelle</h2>
    <p class="muted">Alle Modelle laufen lokal. Beschleunigung: {device}</p>
    <table>
      <tbody>
        {#each models as m}
          <tr class:hl={m.id === dev.missingModel}>
            <td>
              <div>{m.purpose}</div>
              <div class="dim small">{m.name} · {m.license}</div>
            </td>
            <td class="size">{m.sizeMb} MB</td>
            <td class="state">
              {#if progress[m.id]?.error}
                <span class="err" title={progress[m.id].error}>Fehler</span>
              {:else if progress[m.id]}
                {Math.round((progress[m.id].done / Math.max(1, progress[m.id].total)) * 100)} %
              {:else if m.installed}
                <span class="ok">✓ installiert</span>
              {:else}
                <button class="tiny" onclick={() => download([m.id])}>Laden</button>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    <div class="actions">
      {#if missing.length > 1}
        <button onclick={() => download(missing)}>Alle fehlenden laden</button>
      {/if}
      <span class="grow"></span>
      <button class="ghost" onclick={() => (dev.modelsOpen = false)}>Schließen</button>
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
    z-index: 85;
  }
  .dialog {
    width: 540px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 16px 18px;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.6);
  }
  h2 {
    margin: 0 0 4px;
    font-size: 14px;
    font-weight: 600;
  }
  p {
    margin: 0 0 12px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  td {
    padding: 6px 4px;
    border-top: 1px solid var(--line);
  }
  tr.hl td {
    background: #2c2c30;
  }
  .size {
    color: var(--text-2);
    text-align: right;
    white-space: nowrap;
  }
  .state {
    width: 110px;
    text-align: right;
  }
  .ok {
    color: var(--text-2);
  }
  .err {
    color: var(--danger);
  }
  .small {
    font-size: 11px;
  }
  .actions {
    display: flex;
    gap: 8px;
    margin-top: 14px;
  }
</style>
