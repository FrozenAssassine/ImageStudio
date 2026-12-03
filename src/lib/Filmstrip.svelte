<script lang="ts">
  import { thumbUrl, type PhotoRow } from "./api";
  import { app, clickSelect, openContextMenu, saveLayout } from "./state.svelte";
  import Resizer from "./components/Resizer.svelte";

  let { visible }: { visible: PhotoRow[] } = $props();

  let el: HTMLDivElement;
  let width = $state(1000);
  let scrollLeft = $state(0);

  const H = $derived(app.layout.filmH);
  const cellH = $derived(H - 18);
  const W = $derived(Math.round(cellH * 1.12) + 4);

  const first = $derived(Math.max(0, Math.floor(scrollLeft / W) - 4));
  const last = $derived(Math.min(visible.length, Math.ceil((scrollLeft + width) / W) + 4));
  const items = $derived(visible.slice(first, last).map((p, k) => ({ p, i: first + k })));
  const selSet = $derived(new Set(app.selection));

  $effect(() => {
    const ro = new ResizeObserver(() => (width = el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  });

  $effect(() => {
    const id = app.currentId;
    void W;
    if (id == null || !el) return;
    const i = visible.findIndex((p) => p.id === id);
    if (i < 0) return;
    const x = i * W;
    if (x < el.scrollLeft || x + W > el.scrollLeft + el.clientWidth) {
      el.scrollLeft = x - el.clientWidth / 2 + W / 2;
    }
  });

  function wheel(e: WheelEvent) {
    if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
      el.scrollLeft += e.deltaY;
      e.preventDefault();
    }
  }
</script>

<Resizer axis="y" dir={-1} bind:value={app.layout.filmH} min={60} max={260} onend={saveLayout} />
<div class="strip" bind:this={el} style:height="{H}px" onscroll={() => (scrollLeft = el.scrollLeft)} onwheel={wheel}>
  <div class="inner" style:width="{visible.length * W}px">
    {#each items as { p, i } (p.id)}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="cell"
        class:cur={p.id === app.currentId}
        class:sel={selSet.has(p.id)}
        class:rej={p.flag === -1}
        style:left="{i * W}px"
        style:width="{W - 4}px"
        style:height="{cellH}px"
        onclick={(e) => clickSelect(e, p.id, visible)}
        oncontextmenu={(e) => openContextMenu(e, p.id)}
      >
        {#if p.thumbReady}<img src={thumbUrl(p)} alt="" loading="lazy" draggable="false" />{/if}
        {#if p.flag === 1}<span class="f">⚑</span>{/if}
        {#if p.rating}<span class="r">{"★".repeat(p.rating)}</span>{/if}
        {#if p.edited}<span class="e">◐</span>{/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .strip {
    flex: none;
    overflow-x: auto;
    overflow-y: hidden;
    background: var(--bg-2);
    border-top: 1px solid var(--line);
  }
  .inner {
    position: relative;
    height: 100%;
  }
  .cell {
    position: absolute;
    top: 5px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 2px;
    padding: 4px;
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
  .cell.rej img {
    opacity: 0.3;
  }
  img {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
  }
  .f,
  .e,
  .r {
    position: absolute;
    bottom: 1px;
    font-size: 10px;
    color: var(--hi);
    text-shadow: 0 0 3px #000;
  }
  .f {
    left: 5px;
  }
  .r {
    left: 50%;
    transform: translateX(-50%);
    letter-spacing: -1px;
  }
  .e {
    right: 5px;
  }
</style>
