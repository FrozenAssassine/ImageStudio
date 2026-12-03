<script lang="ts">
  import Panel from "../../components/Panel.svelte";
  import { dev, preview, commit } from "../dev.svelte";
  import { curveEval } from "../../color";
  import type { Pt } from "../../edits";

  type Ch = "master" | "r" | "g" | "b";
  let ch = $state<Ch>("master");
  const SIZE = 248;
  let svg: SVGSVGElement;
  let dragIdx = -1;

  const pts = $derived(dev.edits.curve[ch]);
  const path = $derived.by(() => {
    const lut = curveEval(pts as Pt[], 128);
    let d = "";
    for (let i = 0; i < 128; i++) {
      const x = (i / 127) * SIZE, y = (1 - lut[i]) * SIZE;
      d += (i ? "L" : "M") + x.toFixed(1) + " " + y.toFixed(1);
    }
    return d;
  });
  const hist = $derived.by(() => {
    const h = dev.histogram;
    if (!h) return "";
    const src = ch === "r" ? h.r : ch === "g" ? h.g : ch === "b" ? h.b : h.l;
    let max = 1;
    for (let i = 2; i < 254; i++) max = Math.max(max, src[i]);
    let d = `M0 ${SIZE}`;
    for (let i = 0; i < 256; i++) d += `L${((i / 255) * SIZE).toFixed(1)} ${(SIZE - Math.min(1, src[i] / max) * SIZE * 0.9).toFixed(1)}`;
    return d + `L${SIZE} ${SIZE}Z`;
  });
  const color = $derived(ch === "r" ? "#d07070" : ch === "g" ? "#70b070" : ch === "b" ? "#7090d0" : "#ddd");

  function local(e: PointerEvent): [number, number] {
    const r = svg.getBoundingClientRect();
    return [Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)), Math.min(1, Math.max(0, 1 - (e.clientY - r.top) / r.height))];
  }

  function down(e: PointerEvent) {
    const [x, y] = local(e);
    const list = dev.edits.curve[ch];
    let idx = list.findIndex((p) => Math.abs(p[0] - x) < 0.035 && Math.abs(p[1] - y) < 0.06);
    if (idx < 0) {
      list.push([x, y]);
      list.sort((a, b) => a[0] - b[0]);
      idx = list.findIndex((p) => p[0] === x && p[1] === y);
      preview();
    }
    dragIdx = idx;
    svg.setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (dragIdx < 0) return;
    const list = dev.edits.curve[ch];
    let [x, y] = local(e);
    const lo = dragIdx > 0 ? list[dragIdx - 1][0] + 0.01 : 0;
    const hi = dragIdx < list.length - 1 ? list[dragIdx + 1][0] - 0.01 : 1;
    x = Math.min(hi, Math.max(lo, x));
    list[dragIdx] = [x, y];
    preview();
  }
  function up() {
    if (dragIdx < 0) return;
    dragIdx = -1;
    commit("Gradationskurve");
  }
  function dbl(e: MouseEvent) {
    const r = svg.getBoundingClientRect();
    const x = (e.clientX - r.left) / r.width, y = 1 - (e.clientY - r.top) / r.height;
    const list = dev.edits.curve[ch];
    const idx = list.findIndex((p) => Math.abs(p[0] - x) < 0.035 && Math.abs(p[1] - y) < 0.06);
    if (idx > 0 && idx < list.length - 1) {
      list.splice(idx, 1);
      preview();
      commit("Kurvenpunkt entfernt");
    }
  }

  const PRESETS: Record<string, Pt[]> = {
    linear: [[0, 0], [1, 1]],
    medium: [[0, 0], [0.25, 0.21], [0.5, 0.5], [0.75, 0.79], [1, 1]],
    strong: [[0, 0], [0.25, 0.17], [0.5, 0.5], [0.75, 0.84], [1, 1]],
    fade: [[0, 0.07], [0.25, 0.26], [0.75, 0.76], [1, 0.97]],
  };
  function applyPreset(k: string) {
    dev.edits.curve[ch] = PRESETS[k].map((p) => [p[0], p[1]] as Pt);
    preview();
    commit("Gradationskurve");
  }
  function reset() {
    dev.edits.curve = { master: [[0, 0], [1, 1]], r: [[0, 0], [1, 1]], g: [[0, 0], [1, 1]], b: [[0, 0], [1, 1]] };
    preview();
    commit("Gradationskurve zurückgesetzt");
  }
</script>

<Panel title="Gradationskurve" id="curve" onreset={reset}>
  <div class="row bar">
    {#each [["master", "RGB"], ["r", "R"], ["g", "G"], ["b", "B"]] as [k, l]}
      <button class="ghost tiny" class:on={ch === k} onclick={() => (ch = k as Ch)}>{l}</button>
    {/each}
    <span class="grow"></span>
    <select onchange={(e) => { applyPreset((e.target as HTMLSelectElement).value); (e.target as HTMLSelectElement).value = ""; }}>
      <option value="">Vorgabe…</option>
      <option value="linear">Linear</option>
      <option value="medium">Mittlerer Kontrast</option>
      <option value="strong">Starker Kontrast</option>
      <option value="fade">Matt (Fade)</option>
    </select>
  </div>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <svg
    bind:this={svg}
    viewBox="0 0 {SIZE} {SIZE}"
    class="curve"
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    ondblclick={dbl}
  >
    <path d={hist} fill="rgba(255,255,255,0.07)" />
    {#each [1, 2, 3] as k}
      <line x1={(SIZE * k) / 4} y1="0" x2={(SIZE * k) / 4} y2={SIZE} stroke="#333" />
      <line x1="0" y1={(SIZE * k) / 4} x2={SIZE} y2={(SIZE * k) / 4} stroke="#333" />
    {/each}
    <line x1="0" y1={SIZE} x2={SIZE} y2="0" stroke="#3a3a3a" stroke-dasharray="3 3" />
    <path d={path} fill="none" stroke={color} stroke-width="1.5" />
    {#each pts as p}
      <circle cx={p[0] * SIZE} cy={(1 - p[1]) * SIZE} r="4" fill="#1d1d1f" stroke={color} stroke-width="1.5" />
    {/each}
  </svg>
  <div class="dim hint">Klicken: Punkt setzen · Doppelklick: Punkt entfernen</div>
</Panel>

<style>
  .bar {
    gap: 2px;
    margin-bottom: 6px;
  }
  select {
    padding: 1px 4px;
  }
  .curve {
    width: 100%;
    aspect-ratio: 1;
    background: #1b1b1c;
    border: 1px solid var(--line);
    touch-action: none;
    display: block;
  }
  .hint {
    font-size: 10.5px;
    margin-top: 4px;
  }
</style>
