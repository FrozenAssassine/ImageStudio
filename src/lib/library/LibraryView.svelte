<script lang="ts">
  import type { PhotoRow } from "../api";
  import { app, saveLayout } from "../state.svelte";
  import Resizer from "../components/Resizer.svelte";
  import Sources from "./Sources.svelte";
  import FilterBar from "./FilterBar.svelte";
  import Grid from "./Grid.svelte";
  import Loupe from "./Loupe.svelte";
  import InfoPanel from "./InfoPanel.svelte";

  let { visible }: { visible: PhotoRow[] } = $props();
</script>

<div class="lib">
  {#if app.showLeft}
    <aside class="left" style:width="{app.layout.libLeft}px"><Sources /></aside>
    <Resizer bind:value={app.layout.libLeft} min={170} max={480} onend={saveLayout} />
  {/if}
  <section class="center">
    <FilterBar {visible} />
    <div class="stage">
      {#if app.view === "grid"}
        <Grid {visible} />
      {:else}
        <Loupe {visible} />
      {/if}
    </div>
  </section>
  {#if app.showRight}
    <Resizer bind:value={app.layout.libRight} min={220} max={520} dir={-1} onend={saveLayout} />
    <aside class="right" style:width="{app.layout.libRight}px"><InfoPanel /></aside>
  {/if}
</div>

<style>
  .lib {
    flex: 1;
    display: flex;
    min-width: 0;
    min-height: 0;
  }
  .left {
    flex: none;
    background: var(--panel);
    border-right: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .right {
    flex: none;
    background: var(--panel);
    border-left: 1px solid var(--line);
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .center {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .stage {
    flex: 1;
    min-height: 0;
    position: relative;
  }
</style>
