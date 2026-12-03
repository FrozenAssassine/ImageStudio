<script lang="ts">
  import Panel from "../../components/Panel.svelte";
  import Slider from "../../components/Slider.svelte";
  import { dev, preview, commit } from "../dev.svelte";
  import { ADJ_LABELS } from "../../edits";

  const done = (k: string) => (v: number) => commit(`${ADJ_LABELS[k]} ${Math.round(v)}`);
  function reset() {
    Object.assign(dev.edits, {
      vignette: 0,
      vigMidpoint: 50,
      vigRoundness: 0,
      vigFeather: 50,
      grain: 0,
      grainSize: 25,
      grainRough: 50,
    });
    preview();
    commit("Effekte zurückgesetzt");
  }
</script>

<Panel title="Effekte" id="effects" open={false} onreset={reset}>
  <div class="sub">Vignette nach Freistellen</div>
  <Slider label="Betrag" bind:value={dev.edits.vignette} min={-100} max={100} oninput={preview} onchange={done("vignette")} />
  <Slider label="Mittelpunkt" bind:value={dev.edits.vigMidpoint} min={0} max={100} def={50} disabled={!dev.edits.vignette} oninput={preview} onchange={done("vigMidpoint")} />
  <Slider label="Rundheit" bind:value={dev.edits.vigRoundness} min={-100} max={100} disabled={!dev.edits.vignette} oninput={preview} onchange={done("vigRoundness")} />
  <Slider label="Weiche Kante" bind:value={dev.edits.vigFeather} min={0} max={100} def={50} disabled={!dev.edits.vignette} oninput={preview} onchange={done("vigFeather")} />
  <div class="sub">Körnung</div>
  <Slider label="Stärke" bind:value={dev.edits.grain} min={0} max={100} oninput={preview} onchange={done("grain")} />
  <Slider label="Größe" bind:value={dev.edits.grainSize} min={0} max={100} def={25} disabled={!dev.edits.grain} oninput={preview} onchange={done("grainSize")} />
  <Slider label="Unregelm." bind:value={dev.edits.grainRough} min={0} max={100} def={50} disabled={!dev.edits.grain} oninput={preview} onchange={done("grainRough")} />
</Panel>

<style>
  .sub {
    color: var(--dim);
    font-size: 10.5px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    margin: 4px 0 2px;
  }
</style>
