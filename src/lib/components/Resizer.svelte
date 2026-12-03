<script lang="ts">
  interface Props {
    value: number;
    min: number;
    max: number;
    /** "x": vertical bar, resizes width. "y": horizontal bar, resizes height */
    axis?: "x" | "y";
    /** +1: dragging right/down grows, -1: dragging left/up grows */
    dir?: 1 | -1;
    onend?: () => void;
  }
  let { value = $bindable(), min, max, axis = "x", dir = 1, onend }: Props = $props();

  let start = 0;
  let startVal = 0;
  let active = $state(false);

  function down(e: PointerEvent) {
    if (e.button !== 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    active = true;
    start = axis === "x" ? e.clientX : e.clientY;
    startVal = value;
  }
  function move(e: PointerEvent) {
    if (!active) return;
    const d = (axis === "x" ? e.clientX : e.clientY) - start;
    value = Math.round(Math.min(max, Math.max(min, startVal + d * dir)));
  }
  function up() {
    if (!active) return;
    active = false;
    onend?.();
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="rz {axis}"
  class:active
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
></div>

<style>
  .rz {
    flex: none;
    position: relative;
    z-index: 5;
    background: transparent;
  }
  .rz.x {
    width: 5px;
    margin: 0 -2px;
    cursor: col-resize;
  }
  .rz.y {
    height: 5px;
    margin: -2px 0;
    cursor: row-resize;
  }
  .rz:hover,
  .rz.active {
    background: #45454a;
  }
</style>
