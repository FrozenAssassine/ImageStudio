<script lang="ts">
  import { thumbUrl, type PhotoRow } from "../api";
  import { app, LABELS, clickSelect, openContextMenu } from "../state.svelte";

  let { visible }: { visible: PhotoRow[] } = $props();

  let el: HTMLDivElement;
  let width = $state(800);
  let height = $state(600);
  let scrollTop = $state(0);
  const GAP = 4;
  const PAD = 8;

  const cell = $derived(app.thumbSize);
  const cols = $derived(Math.max(1, Math.floor((width - PAD * 2 + GAP) / (cell + GAP))));
  const cellW = $derived((width - PAD * 2 - GAP * (cols - 1)) / cols);
  const cellH = $derived(cellW + 0);
  const rows = $derived(Math.ceil(visible.length / cols));
  const total = $derived(rows * (cellH + GAP) + PAD * 2);
  const first = $derived(Math.max(0, Math.floor((scrollTop - PAD) / (cellH + GAP)) - 2));
  const last = $derived(Math.min(rows, Math.ceil((scrollTop + height) / (cellH + GAP)) + 2));
  const items = $derived(visible.slice(first * cols, last * cols).map((p, i) => ({ p, i: first * cols + i })));
  const selSet = $derived(new Set(app.selection));

  $effect(() => {
    (window as any).__gridCols = cols;
  });

  $effect(() => {
    const ro = new ResizeObserver(() => {
      width = el.clientWidth;
      height = el.clientHeight;
    });
    ro.observe(el);
    return () => ro.disconnect();
  });

  // keep the current photo visible
  $effect(() => {
    const id = app.currentId;
    if (id == null || !el) return;
    const idx = visible.findIndex((p) => p.id === id);
    if (idx < 0) return;
    const r = Math.floor(idx / cols);
    const top = PAD + r * (cellH + GAP);
    if (top < el.scrollTop) el.scrollTop = top - PAD;
    else if (top + cellH > el.scrollTop + el.clientHeight) el.scrollTop = top + cellH - el.clientHeight + PAD;
  });

  const labelColor = (id: string) => LABELS.find((l) => l.id === id)?.color;
</script>

<div class="grid scroll" bind:this={el} onscroll={() => (scrollTop = el.scrollTop)}>
  {#if !visible.length}
    <div class="empty">
      {#if app.photos.length === 0}
        <p>Die Library ist leer.</p>
        <button class="primary" onclick={() => (app.importOpen = true)}>Fotos importieren…</button>
      {:else}
        <p class="muted">Keine Fotos für diese Auswahl / diesen Filter.</p>
      {/if}
    </div>
  {/if}
  <div class="spacer" style:height="{total}px">
    {#each items as { p, i } (p.id)}
      {@const r = Math.floor(i / cols)}
      {@const c = i % cols}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="cell"
        class:sel={selSet.has(p.id)}
        class:cur={p.id === app.currentId}
        class:rejected={p.flag === -1}
        style:left="{PAD + c * (cellW + GAP)}px"
        style:top="{PAD + r * (cellH + GAP)}px"
        style:width="{cellW}px"
        style:height="{cellH}px"
        onclick={(e) => clickSelect(e, p.id, visible)}
        oncontextmenu={(e) => openContextMenu(e, p.id)}
        ondblclick={() => (app.view = "loupe")}
      >
        <div class="img">
          {#if p.thumbReady}
            <img src={thumbUrl(p)} alt="" loading="lazy" decoding="async" draggable="false" />
          {:else}
            <div class="ph"></div>
          {/if}
        </div>
        <div class="meta">
          {#if p.flag === 1}<span class="flag" title="Pick">⚑</span>{/if}
          {#if p.flag === -1}<span class="flag rej" title="Abgelehnt">✕</span>{/if}
          {#if p.rating}<span class="rating">{"★".repeat(p.rating)}</span>{/if}
          <span class="grow"></span>
          {#if p.edited}<span class="edited" title="Bearbeitet">◐</span>{/if}
          {#if p.label}<span class="lbl" style:background={labelColor(p.label)}></span>{/if}
          {#if cellW > 120}<span class="ext">{p.sidecar ? p.ext.toUpperCase() + "+J" : p.ext.toUpperCase()}</span>{/if}
        </div>
      </div>
    {/each}
  </div>
</div>

<style>
  .grid {
    position: absolute;
    inset: 0;
    background: var(--bg);
  }
  .spacer {
    position: relative;
  }
  .cell {
    position: absolute;
    background: var(--bg-2);
    border-radius: 3px;
    padding: 8px 8px 20px;
    contain: strict;
  }
  .cell:hover {
    background: var(--panel-2);
  }
  .cell.sel {
    background: var(--sel);
  }
  .cell.cur {
    box-shadow: inset 0 0 0 1px #9a9aa0;
  }
  .cell.rejected .img {
    opacity: 0.3;
  }
  .img {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .img img {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.5);
  }
  .ph {
    width: 70%;
    height: 50%;
    background: #262628;
  }
  .meta {
    position: absolute;
    left: 8px;
    right: 8px;
    bottom: 3px;
    height: 15px;
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 10.5px;
    color: var(--text-2);
  }
  .flag {
    color: var(--hi);
  }
  .flag.rej {
    color: var(--danger);
  }
  .rating {
    letter-spacing: -1px;
    color: var(--text);
  }
  .lbl {
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .ext {
    color: var(--dim);
    font-size: 9.5px;
  }
  .edited {
    color: var(--text-2);
  }
  .empty {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    z-index: 1;
  }
</style>
