<script lang="ts">
  import type { PhotoRow } from "../api";
  import { app, saveLayout } from "../state.svelte";
  import Resizer from "../components/Resizer.svelte";
  import { dev, loadPhoto, redraw, switchSource } from "./dev.svelte";
  import { photoById } from "../state.svelte";
  import Canvas from "./Canvas.svelte";
  import Histogram from "./Histogram.svelte";
  import LeftPanel from "./LeftPanel.svelte";
  import BasicPanel from "./panels/BasicPanel.svelte";
  import CurvePanel from "./panels/CurvePanel.svelte";
  import HslPanel from "./panels/HslPanel.svelte";
  import GradingPanel from "./panels/GradingPanel.svelte";
  import DetailPanel from "./panels/DetailPanel.svelte";
  import EffectsPanel from "./panels/EffectsPanel.svelte";
  import MaskPanel from "./panels/MaskPanel.svelte";
  import CropPanel from "./panels/CropPanel.svelte";
  import AiPanel from "./panels/AiPanel.svelte";
  import ClonePanel from "./panels/ClonePanel.svelte";
  import type { Tool } from "./dev.svelte";

  let {}: { visible: PhotoRow[] } = $props();

  $effect(() => {
    if (app.currentId != null) loadPhoto(app.currentId);
  });

  const tools: { id: Tool; icon: string; title: string; key: string }[] = [
    { id: "crop", icon: "⛶", title: "Freistellen & Ausrichten", key: "R" },
    { id: "linear", icon: "▤", title: "Linearer Verlauf", key: "M" },
    { id: "radial", icon: "◎", title: "Radialverlauf", key: "Shift+M" },
    { id: "brush", icon: "✎", title: "Pinsel", key: "K" },
    { id: "retouch", icon: "✚", title: "Entfernen & Generatives Füllen", key: "Q" },
    { id: "clone", icon: "⎘", title: "Kopierstempel (Alt+Klick = Quelle)", key: "S" },
  ];
  let showMasks = $state(false);
  const masking = $derived(
    showMasks || dev.tool === "linear" || dev.tool === "radial" || dev.tool === "brush" || dev.activeMask >= 0 || dev.edits.masks.length > 0,
  );
  function pickTool(id: Tool) {
    dev.addMode = null;
    dev.tool = dev.tool === id ? "none" : id;
  }
</script>

<div class="develop">
  {#if app.showLeft}
    <aside class="left" style:width="{app.layout.devLeft}px"><LeftPanel /></aside>
    <Resizer bind:value={app.layout.devLeft} min={170} max={480} onend={saveLayout} />
  {/if}

  <section class="center">
    <div class="stage"><Canvas /></div>
    <div class="toolbar">
      <button class="ghost" class:on={dev.before} onclick={() => { dev.before = !dev.before; redraw(); }} title="Vorher/Nachher (Shift+V)">Vorher</button>
      <div class="seg">
        <button class:on={dev.zoom === "fit"} onclick={() => (dev.zoom = "fit")} title="Einpassen (Z)">Einpassen</button>
        <button class:on={dev.zoom === "100" && dev.zoomK === 1} onclick={() => { dev.zoomK = 1; dev.zoom = "100"; }} title="100 % (Z)">100 %</button>
      </div>
      {#if dev.zoom === "100"}<span class="muted">{Math.round(dev.zoomK * 100)} %</span>{/if}
      <div class="seg" style="display:none">
      </div>
      {#if photoById(dev.photoId)?.sidecar}
        {@const cur = photoById(dev.photoId)!}
        <div class="seg" title="Welche Datei des RAW+JPEG-Paars bearbeitet wird">
          <button class:on={cur.isRaw} disabled={dev.loading} onclick={() => !cur.isRaw && switchSource()}>RAW</button>
          <button class:on={!cur.isRaw} disabled={dev.loading} onclick={() => cur.isRaw && switchSource()}>JPEG</button>
        </div>
      {/if}
      <span class="grow"></span>
      {#if dev.info}
        <span class="dim">
          {dev.info.fullWidth} × {dev.info.fullHeight}{dev.info.isRaw ? " · RAW" : ""} · {dev.info.decodeMs} ms
        </span>
      {/if}
    </div>
  </section>

  {#if app.showRight}
    <Resizer bind:value={app.layout.devRight} min={270} max={600} dir={-1} onend={saveLayout} />
    <aside class="right" style:width="{app.layout.devRight}px">
      <Histogram />
      <div class="tools">
        {#each tools as t}
          <button
            class="ghost tool"
            class:on={dev.tool === t.id}
            title="{t.title} ({t.key})"
            onclick={() => pickTool(t.id)}
          >{t.icon}</button>
        {/each}
        <button class="ghost tool" class:on={masking} title="Masken (Motiv, Himmel, Objekte, Verläufe, Pinsel)" onclick={() => (showMasks = !showMasks)}>◑</button>
      </div>
      <div class="panels scroll">
        {#if dev.tool === "crop"}
          <CropPanel />
        {/if}
        {#if dev.tool === "retouch"}
          <AiPanel />
        {/if}
        {#if dev.tool === "clone"}
          <ClonePanel />
        {/if}
        {#if masking}
          <MaskPanel />
        {/if}
        {#if dev.activeMask < 0}
          <BasicPanel />
          {#if dev.tool !== "retouch"}<AiPanel />{/if}
          <CurvePanel />
          <HslPanel />
          <GradingPanel />
          <DetailPanel />
          <EffectsPanel />
        {/if}
      </div>
    </aside>
  {/if}
</div>

<style>
  .develop {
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
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .center {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .stage {
    flex: 1;
    position: relative;
    min-height: 0;
  }
  .toolbar {
    height: 32px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 10px;
    background: var(--bg-2);
    border-top: 1px solid var(--line);
  }
  .seg {
    display: flex;
    gap: 1px;
  }
  .seg button {
    border-radius: 0;
    background: var(--panel);
    padding: 2px 9px;
  }
  .seg button:first-child {
    border-radius: 3px 0 0 3px;
  }
  .seg button:last-child {
    border-radius: 0 3px 3px 0;
  }
  .seg button.on {
    background: var(--sel);
  }
  .tools {
    display: flex;
    justify-content: space-around;
    padding: 4px 10px;
    border-bottom: 1px solid var(--line);
  }
  .tool {
    font-size: 15px;
    width: 40px;
    padding: 2px 0;
  }
  .panels {
    flex: 1;
    min-height: 0;
  }
</style>
