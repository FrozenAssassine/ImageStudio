<script lang="ts">
  import Slider from "../../components/Slider.svelte";
  import { dev, preview, commit, getRenderer } from "../dev.svelte";
  import { ASPECTS } from "../../edits";
  import { applyAspect, fitCrop, defaultCrop } from "../crop";
  import { rotateSelected } from "../../state.svelte";

  $effect(() => {
    if (dev.tool === "crop" && !dev.edits.crop) {
      dev.edits.crop = defaultCrop();
      preview();
    }
  });

  function dims() {
    const r = getRenderer();
    return r ? [r.srcW, r.srcH] : [1, 1];
  }

  function setAspect(id: string) {
    if (!dev.edits.crop) return;
    const [W, H] = dims();
    dev.edits.crop = applyAspect({ ...dev.edits.crop, aspect: id }, W, H);
    preview();
    commit(`Seitenverhältnis ${id}`);
  }
  function swap() {
    const c = dev.edits.crop;
    if (!c) return;
    const [W, H] = dims();
    const map: Record<string, string> = { "4:5": "5:4", "5:4": "4:5", "3:2": "2:3", "2:3": "3:2", "4:3": "3:4", "3:4": "4:3", "16:9": "9:16", "9:16": "16:9" };
    const pxW = c.h * H, pxH = c.w * W;
    let next = { ...c, w: pxW / W, h: pxH / H, aspect: map[c.aspect] ?? c.aspect };
    next = fitCrop(next, W, H);
    dev.edits.crop = next;
    preview();
    commit("Ausrichtung des Ausschnitts");
  }
  function angle(v: number) {
    if (!dev.edits.crop) return;
    const [W, H] = dims();
    dev.edits.crop = fitCrop({ ...dev.edits.crop, angle: v }, W, H);
    preview();
  }
  function reset() {
    dev.edits.crop = defaultCrop();
    preview();
    commit("Freistellen zurückgesetzt");
  }
  function remove() {
    dev.edits.crop = null;
    dev.tool = "none";
    preview();
    commit("Freistellen entfernt");
  }
</script>

{#if dev.edits.crop}
  <div class="crop">
    <div class="row">
      <span class="muted lab">Seitenverh.</span>
      <select value={dev.edits.crop.aspect} onchange={(e) => setAspect((e.target as HTMLSelectElement).value)}>
        {#each ASPECTS as a}<option value={a.id}>{a.label}</option>{/each}
      </select>
      <button class="ghost tiny" title="Hoch/Quer tauschen" onclick={swap}>⤾</button>
      <button class="ghost tiny" title="90° nach links drehen (Taste [)" onclick={() => rotateSelected(false)}>⤾ 90°</button>
      <button class="ghost tiny" title="90° nach rechts drehen (Taste ])" onclick={() => rotateSelected(true)}>⤿ 90°</button>
    </div>
    <Slider label="Winkel" value={dev.edits.crop.angle} min={-45} max={45} step={0.1} decimals={1} suffix="°"
      oninput={angle} onchange={() => commit("Ausrichten")} />
    <div class="row btns">
      <button class="ghost tiny" onclick={reset}>Zurücksetzen</button>
      <button class="ghost tiny" onclick={remove}>Entfernen</button>
      <span class="grow"></span>
      <button class="tiny" onclick={() => (dev.tool = "none")}>Fertig</button>
    </div>
    <div class="dim hint">Ecken/Kanten ziehen · außerhalb ziehen = drehen · Shift = freies Verhältnis</div>
  </div>
{/if}

<style>
  .crop {
    padding: 6px 12px 10px;
    border-bottom: 1px solid var(--line);
  }
  .lab {
    width: 86px;
  }
  select {
    flex: 1;
    padding: 1px 4px;
  }
  .row {
    margin-bottom: 4px;
  }
  .btns {
    gap: 4px;
    margin-top: 6px;
  }
  .hint {
    font-size: 10.5px;
    margin-top: 4px;
  }
</style>
