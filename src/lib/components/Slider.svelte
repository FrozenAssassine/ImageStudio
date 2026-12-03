<script lang="ts">
  interface Props {
    label: string;
    value: number;
    min: number;
    max: number;
    step?: number;
    def?: number;
    decimals?: number;
    sign?: boolean;
    gradient?: string;
    suffix?: string;
    disabled?: boolean;
    log?: boolean;
    oninput?: (v: number) => void;
    onchange?: (v: number) => void;
  }
  let {
    label,
    value = $bindable(),
    min,
    max,
    step = 1,
    def = 0,
    decimals = 0,
    sign = true,
    gradient = "",
    suffix = "",
    disabled = false,
    log = false,
    oninput,
    onchange,
  }: Props = $props();

  let track: HTMLDivElement;
  let dragging = $state(false);
  let editing = $state(false);
  let text = $state("");
  let startVal = 0;

  const bipolar = $derived(min < 0 && max > 0);
  const toFrac = (v: number) =>
    log ? Math.log(Math.min(max, Math.max(min, v)) / min) / Math.log(max / min) : (Math.min(max, Math.max(min, v)) - min) / (max - min);
  const fromFrac = (f: number) => (log ? min * Math.pow(max / min, f) : min + f * (max - min));
  const frac = $derived(toFrac(value));
  const zero = $derived(bipolar ? (0 - min) / (max - min) : 0);
  const display = $derived.by(() => {
    const v = value.toFixed(decimals);
    return (sign && bipolar && value > 0 ? "+" : "") + v + suffix;
  });

  function snap(v: number) {
    v = Math.min(max, Math.max(min, v));
    return Math.round(v / step) * step;
  }

  function fromEvent(e: PointerEvent, fine: boolean) {
    const r = track.getBoundingClientRect();
    const f = (e.clientX - r.left) / r.width;
    if (fine) return snap(fromFrac(toFrac(startVal) + (e.movementX / r.width) * 0.1));
    return snap(fromFrac(Math.min(1, Math.max(0, f))));
  }

  function down(e: PointerEvent) {
    if (disabled || e.button !== 0) return;
    track.setPointerCapture(e.pointerId);
    dragging = true;
    startVal = value;
    const v = fromEvent(e, false);
    if (v !== value) {
      value = v;
      oninput?.(v);
    }
  }
  function move(e: PointerEvent) {
    if (!dragging) return;
    startVal = value;
    const v = fromEvent(e, e.shiftKey);
    if (v !== value) {
      value = v;
      oninput?.(v);
    }
  }
  function up() {
    if (!dragging) return;
    dragging = false;
    onchange?.(value);
  }
  function reset() {
    if (disabled) return;
    value = def;
    oninput?.(def);
    onchange?.(def);
  }
  function startEdit() {
    if (disabled) return;
    text = value.toFixed(decimals);
    editing = true;
  }
  function finishEdit(apply: boolean) {
    editing = false;
    if (!apply) return;
    const v = parseFloat(text.replace(",", "."));
    if (!isNaN(v)) {
      value = snap(v);
      oninput?.(value);
      onchange?.(value);
    }
  }
  function wheel(e: WheelEvent) {
    if (disabled || !e.altKey) return;
    e.preventDefault();
    value = snap(value + (e.deltaY < 0 ? step : -step) * (e.shiftKey ? 10 : 1));
    oninput?.(value);
    onchange?.(value);
  }
</script>

<div class="slider" class:disabled onwheel={wheel}>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <span class="label" ondblclick={reset} title="Doppelklick: zurücksetzen">{label}</span>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="track"
    bind:this={track}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    ondblclick={reset}
  >
    <div class="rail" style:background={gradient || null}></div>
    {#if !gradient}
      <div
        class="fill"
        style:left="{Math.min(zero, frac) * 100}%"
        style:width="{Math.abs(frac - zero) * 100}%"
      ></div>
    {/if}
    {#if bipolar}<div class="center" style:left="{zero * 100}%"></div>{/if}
    <div class="thumb" class:active={dragging} style:left="{frac * 100}%"></div>
  </div>
  {#if editing}
    <!-- svelte-ignore a11y_autofocus -->
    <input
      class="val-input"
      bind:value={text}
      autofocus
      onkeydown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finishEdit(true);
        if (e.key === "Escape") finishEdit(false);
      }}
      onblur={() => finishEdit(true)}
    />
  {:else}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <span class="val" class:changed={Math.abs(value - def) > 1e-9} onclick={startEdit}>{display}</span>
  {/if}
</div>

<style>
  .slider {
    display: grid;
    grid-template-columns: 92px 1fr 44px;
    align-items: center;
    gap: 6px;
    height: 21px;
  }
  .slider.disabled {
    opacity: 0.4;
  }
  .label {
    color: var(--text-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .label:hover {
    color: var(--text);
  }
  .track {
    position: relative;
    height: 17px;
    touch-action: none;
  }
  .rail {
    position: absolute;
    left: 0;
    right: 0;
    top: 8px;
    height: 2px;
    background: var(--track);
    border-radius: 1px;
  }
  .fill {
    position: absolute;
    top: 8px;
    height: 2px;
    background: var(--fill);
  }
  .center {
    position: absolute;
    top: 6px;
    width: 1px;
    height: 6px;
    background: #55555a;
  }
  .thumb {
    position: absolute;
    top: 4px;
    width: 9px;
    height: 9px;
    margin-left: -4.5px;
    border-radius: 50%;
    background: #bdbdc1;
    box-shadow: 0 0 0 2px var(--panel);
  }
  .track:hover .thumb,
  .thumb.active {
    background: #f2f2f4;
  }
  .val {
    text-align: right;
    font-variant-numeric: tabular-nums;
    color: var(--text-2);
  }
  .val.changed {
    color: var(--hi);
  }
  .val-input {
    width: 44px;
    padding: 0 3px;
    height: 18px;
    text-align: right;
  }
</style>
