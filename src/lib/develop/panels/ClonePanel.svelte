<script lang="ts">
  import Panel from "../../components/Panel.svelte";
  import Slider from "../../components/Slider.svelte";
  import { dev } from "../dev.svelte";
</script>

<Panel title="Kopierstempel" id="clone">
  <Slider label="Größe" value={Math.round(dev.brush.size * 1000)} min={2} max={300} def={40} sign={false}
    oninput={(v) => (dev.brush.size = v / 1000)} />
  <Slider label="Weiche Kante" value={Math.round(dev.brush.feather * 100)} min={0} max={100} def={60} sign={false}
    oninput={(v) => (dev.brush.feather = v / 100)} />
  <div class="row">
    <span class="dim">{dev.cloneSrc ? "Quelle gesetzt" : "Keine Quelle"}</span>
    <button class="ghost tiny" disabled={!dev.cloneSrc} onclick={() => { dev.cloneSrc = null; dev.cloneOffset = null; }}>Zurücksetzen</button>
  </div>
  <div class="dim hint">Alt+Klick legt die Quelle fest, dann über die Stelle malen. Der Abstand bleibt für weitere Striche gleich (ausgerichtet), bis du neu Alt+klickst. Jeder Strich wird nicht-destruktiv als Retusche gespeichert.</div>
</Panel>

<style>
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 6px 0;
  }
  .hint {
    font-size: 11px;
    line-height: 1.4;
  }
</style>
