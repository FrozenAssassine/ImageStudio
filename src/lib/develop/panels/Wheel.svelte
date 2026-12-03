<script lang="ts">
  import type { Grade } from "../../edits";

  interface Props {
    g: Grade;
    size?: number;
    label: string;
    oninput: () => void;
    onchange: () => void;
  }
  let { g, size = 78, label, oninput, onchange }: Props = $props();

  let el: HTMLDivElement;
  let drag = false;

  // hue 0 = red at the right, counter-clockwise like a colour wheel
  const px = $derived(Math.cos((g.h * Math.PI) / 180) * (g.s / 100) * (size / 2));
  const py = $derived(-Math.sin((g.h * Math.PI) / 180) * (g.s / 100) * (size / 2));

  function set(e: PointerEvent) {
    const r = el.getBoundingClientRect();
    const dx = e.clientX - r.left - r.width / 2;
    const dy = -(e.clientY - r.top - r.height / 2);
    let h = (Math.atan2(dy, dx) * 180) / Math.PI;
    if (h < 0) h += 360;
    let s = Math.min(1, Math.hypot(dx, dy) / (r.width / 2)) * 100;
    if (e.shiftKey) s = g.s; // shift: change hue only
    g.h = Math.round(h);
    g.s = Math.round(s);
    oninput();
  }
  function down(e: PointerEvent) {
    drag = true;
    el.setPointerCapture(e.pointerId);
    set(e);
  }
  function move(e: PointerEvent) {
    if (drag) set(e);
  }
  function up() {
    if (!drag) return;
    drag = false;
    onchange();
  }
  function reset() {
    g.h = 0;
    g.s = 0;
    oninput();
    onchange();
  }
</script>

<div class="w">
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="wheel"
    bind:this={el}
    style:width="{size}px"
    style:height="{size}px"
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    ondblclick={reset}
  >
    <div class="dot" style:transform="translate({px}px, {py}px)"></div>
  </div>
  <span class="lab">{label}</span>
  <span class="val">{g.s ? `${g.h}° · ${g.s}` : "–"}</span>
</div>

<style>
  .w {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
  }
  .wheel {
    position: relative;
    border-radius: 50%;
    background:
      radial-gradient(circle, rgba(128, 128, 128, 1) 0%, rgba(128, 128, 128, 0) 72%),
      conic-gradient(from 90deg, #b36a6a, #a86a9e, #6a74b3, #6aa6b3, #6ab36f, #9fb36a, #b3a66a, #b3866a, #b36a6a);
    opacity: 0.85;
    touch-action: none;
    box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.4);
  }
  .dot {
    position: absolute;
    left: 50%;
    top: 50%;
    width: 9px;
    height: 9px;
    margin: -4.5px 0 0 -4.5px;
    border-radius: 50%;
    background: #eee;
    box-shadow: 0 0 0 1.5px #222;
  }
  .lab {
    color: var(--text-2);
    font-size: 11px;
  }
  .val {
    color: var(--dim);
    font-size: 10px;
    font-variant-numeric: tabular-nums;
  }
</style>
