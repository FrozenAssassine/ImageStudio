<script lang="ts">
  import Panel from "../../components/Panel.svelte";
  import Slider from "../../components/Slider.svelte";
  import { dev, preview, commit } from "../dev.svelte";
  import { ADJ_LABELS } from "../../edits";

  const done = (k: string) => (v: number) => commit(`${ADJ_LABELS[k]} ${Math.round(v * 10) / 10}`);
  function reset() {
    const raw = dev.info?.isRaw ?? true;
    Object.assign(dev.edits, {
      sharpen: raw ? 40 : 0,
      sharpenRadius: 1,
      sharpenDetail: 25,
      sharpenMasking: 0,
      nrLuma: 0,
      nrColor: raw ? 25 : 0,
    });
    preview();
    commit("Details zurückgesetzt");
  }
</script>

<Panel title="Details" id="detail" open={false} onreset={reset}>
  <div class="sub">Schärfen</div>
  <Slider label="Betrag" bind:value={dev.edits.sharpen} min={0} max={150} def={dev.info?.isRaw ? 40 : 0} oninput={preview} onchange={done("sharpen")} />
  <Slider label="Radius" bind:value={dev.edits.sharpenRadius} min={0.5} max={3} step={0.1} decimals={1} def={1} oninput={preview} onchange={done("sharpenRadius")} />
  <Slider label="Details" bind:value={dev.edits.sharpenDetail} min={0} max={100} def={25} oninput={preview} onchange={done("sharpenDetail")} />
  <Slider label="Maskieren" bind:value={dev.edits.sharpenMasking} min={0} max={100} oninput={preview} onchange={done("sharpenMasking")} />
  <div class="sub">Rauschreduzierung</div>
  <Slider label="Luminanz" bind:value={dev.edits.nrLuma} min={0} max={100} oninput={preview} onchange={done("nrLuma")} />
  <Slider label="Farbe" bind:value={dev.edits.nrColor} min={0} max={100} def={dev.info?.isRaw ? 25 : 0} oninput={preview} onchange={done("nrColor")} />
  <div class="dim hint">Schärfe und Rauschen am besten in der 100 %-Ansicht beurteilen (Z).</div>
</Panel>

<style>
  .sub {
    color: var(--dim);
    font-size: 10.5px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    margin: 4px 0 2px;
  }
  .hint {
    font-size: 10.5px;
    margin-top: 6px;
  }
</style>
