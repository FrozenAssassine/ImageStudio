<script lang="ts">
  import Panel from "../../components/Panel.svelte";
  import Slider from "../../components/Slider.svelte";
  import { dev, preview, commit } from "../dev.svelte";
  import { HSL_BANDS, HSL_COLORS } from "../../edits";

  type Mode = "hue" | "sat" | "lum";
  let mode = $state<Mode>("hue");
  const titles: Record<Mode, string> = { hue: "Farbton", sat: "Sättigung", lum: "Luminanz" };

  function grad(i: number) {
    if (mode === "hue") {
      const prev = HSL_COLORS[(i + 7) % 8], next = HSL_COLORS[(i + 1) % 8];
      return `linear-gradient(90deg, ${prev}, ${HSL_COLORS[i]} 50%, ${next})`;
    }
    if (mode === "sat") return `linear-gradient(90deg, #808080, ${HSL_COLORS[i]})`;
    return `linear-gradient(90deg, #202020, ${HSL_COLORS[i]} 50%, #e8e8e8)`;
  }
  function reset() {
    dev.edits.hsl = { hue: Array(8).fill(0), sat: Array(8).fill(0), lum: Array(8).fill(0) };
    preview();
    commit("Farbmischer zurückgesetzt");
  }
</script>

<Panel title={dev.edits.bw ? "S/W-Mischer" : "Farbmischer"} id="hsl" onreset={reset}>
  {#if !dev.edits.bw}
    <div class="row tabs">
      {#each ["hue", "sat", "lum"] as m}
        <button class="ghost tiny" class:on={mode === m} onclick={() => (mode = m as Mode)}>{titles[m as Mode]}</button>
      {/each}
    </div>
  {/if}
  {#each HSL_BANDS as name, i}
    {#if dev.edits.bw}
      <Slider label={name} bind:value={dev.edits.hsl.lum[i]} min={-100} max={100} gradient={`linear-gradient(90deg,#202020,${HSL_COLORS[i]} 50%,#e8e8e8)`}
        oninput={preview} onchange={(v) => commit(`S/W ${name} ${v}`)} />
    {:else}
      <Slider label={name} bind:value={dev.edits.hsl[mode][i]} min={-100} max={100} gradient={grad(i)}
        oninput={preview} onchange={(v) => commit(`${titles[mode]} ${name} ${v}`)} />
    {/if}
  {/each}
</Panel>

<style>
  .tabs {
    gap: 2px;
    margin-bottom: 6px;
  }
</style>
