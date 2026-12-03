<script lang="ts">
  import Panel from "../../components/Panel.svelte";
  import Slider from "../../components/Slider.svelte";
  import Wheel from "./Wheel.svelte";
  import { dev, preview, commit } from "../dev.svelte";

  function reset() {
    const z = () => ({ h: 0, s: 0, l: 0 });
    dev.edits.grading = { shadows: z(), mids: z(), highs: z(), global: z(), blending: 50, balance: 0 };
    preview();
    commit("Color Grading zurückgesetzt");
  }
</script>

<Panel title="Color Grading" id="grading" open={false} onreset={reset}>
  <div class="global">
    <Wheel g={dev.edits.grading.global} size={64} label="Global" oninput={preview} onchange={() => commit("Color Grading Global")} />
  </div>
  <div class="three">
    <Wheel g={dev.edits.grading.shadows} label="Tiefen" oninput={preview} onchange={() => commit("Color Grading Tiefen")} />
    <Wheel g={dev.edits.grading.mids} label="Mitteltöne" oninput={preview} onchange={() => commit("Color Grading Mitteltöne")} />
    <Wheel g={dev.edits.grading.highs} label="Lichter" oninput={preview} onchange={() => commit("Color Grading Lichter")} />
  </div>
  <Slider label="Lum. Tiefen" bind:value={dev.edits.grading.shadows.l} min={-100} max={100} oninput={preview} onchange={() => commit("Luminanz Tiefen")} />
  <Slider label="Lum. Mitten" bind:value={dev.edits.grading.mids.l} min={-100} max={100} oninput={preview} onchange={() => commit("Luminanz Mitteltöne")} />
  <Slider label="Lum. Lichter" bind:value={dev.edits.grading.highs.l} min={-100} max={100} oninput={preview} onchange={() => commit("Luminanz Lichter")} />
  <Slider label="Lum. Global" bind:value={dev.edits.grading.global.l} min={-100} max={100} oninput={preview} onchange={() => commit("Luminanz Global")} />
  <Slider label="Überblendung" bind:value={dev.edits.grading.blending} min={0} max={100} def={50} oninput={preview} onchange={() => commit("Überblendung")} />
  <Slider label="Abgleich" bind:value={dev.edits.grading.balance} min={-100} max={100} oninput={preview} onchange={() => commit("Abgleich")} />
</Panel>

<style>
  .global {
    display: flex;
    justify-content: center;
    margin: 4px 0 8px;
  }
  .three {
    display: flex;
    justify-content: space-between;
    margin-bottom: 8px;
  }
</style>
