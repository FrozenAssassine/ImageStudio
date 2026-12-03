<script lang="ts">
  import { dev, aiSelect } from "../dev.svelte";
  import { SEMANTIC_GROUPS, type CompMode } from "../../edits";

  interface Props {
    label: string;
    mode: CompMode | null;
    primary?: boolean;
  }
  let { label, mode, primary = false }: Props = $props();

  let open = $state(false);
  let sub = $state(false);
  let btn: HTMLButtonElement;
  let pos = $state({ x: 0, y: 0 });

  function toggle(e: MouseEvent) {
    e.stopPropagation();
    const r = btn.getBoundingClientRect();
    pos = { x: Math.min(r.left, window.innerWidth - 230), y: r.bottom + 2 };
    open = !open;
    sub = false;
  }
  function shape(type: "linear" | "radial" | "brush") {
    open = false;
    dev.addMode = mode;
    dev.tool = type;
  }
  function ai(kind: "subject" | "sky" | "semantic", classes: number[], label: string) {
    open = false;
    dev.addMode = mode;
    dev.tool = "none";
    aiSelect(kind, classes, label);
  }
</script>

<svelte:window onclick={() => (open = false)} />

<button bind:this={btn} class="tiny" class:primary class:ghost={!primary} onclick={toggle} disabled={!!dev.aiBusy}>{label} ▾</button>
{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="menu" style:left="{pos.x}px" style:top="{pos.y}px" onclick={(e) => e.stopPropagation()}>
    <div class="grp">KI</div>
    <button onclick={() => ai("subject", [], "Motiv")}>Motiv auswählen</button>
    <button onclick={() => ai("sky", [2], "Himmel")}>Himmel auswählen</button>
    <button class="has-sub" onclick={() => (sub = !sub)}>Objekte auswählen <span>{sub ? "▾" : "▸"}</span></button>
    {#if sub}
      {#each SEMANTIC_GROUPS as g}
        <button class="subitem" onclick={() => ai("semantic", g.classes, g.label)}>{g.label}</button>
      {/each}
    {/if}
    <div class="sep"></div>
    <button onclick={() => shape("linear")}>Linearer Verlauf <span class="k">M</span></button>
    <button onclick={() => shape("radial")}>Radialverlauf <span class="k">Shift+M</span></button>
    <button onclick={() => shape("brush")}>Pinsel <span class="k">K</span></button>
  </div>
{/if}

<style>
  .menu {
    position: fixed;
    z-index: 95;
    min-width: 220px;
    background: var(--panel);
    border: 1px solid #38383c;
    border-radius: 4px;
    padding: 4px;
    display: flex;
    flex-direction: column;
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.55);
  }
  .menu button {
    display: flex;
    justify-content: space-between;
    background: transparent;
    text-align: left;
    padding: 4px 10px;
  }
  .menu button:hover {
    background: var(--sel);
  }
  .subitem {
    padding-left: 22px !important;
    color: var(--text-2);
  }
  .grp {
    color: var(--dim);
    font-size: 10.5px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    padding: 3px 10px 1px;
  }
  .sep {
    height: 1px;
    background: var(--line);
    margin: 4px 2px;
  }
  .k {
    color: var(--dim);
    font-size: 11px;
  }
</style>
