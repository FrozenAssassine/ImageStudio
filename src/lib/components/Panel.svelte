<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    id: string;
    open?: boolean;
    children: Snippet;
    actions?: Snippet;
    onreset?: () => void;
  }
  let { title, id, open = true, children, actions, onreset }: Props = $props();

  const key = () => `panel:${id}`;
  let isOpen = $state(readOpen());

  function readOpen() {
    try {
      const v = localStorage.getItem(key());
      return v === null ? open : v === "1";
    } catch {
      return open;
    }
  }
  function toggle() {
    isOpen = !isOpen;
    try {
      localStorage.setItem(key(), isOpen ? "1" : "0");
    } catch {}
  }
</script>

<section class="panel">
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <header onclick={toggle} ondblclick={(e) => { e.stopPropagation(); onreset?.(); }}>
    <span class="caret" class:open={isOpen}>▸</span>
    <span class="title">{title}</span>
    <span class="grow"></span>
    {#if actions}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <span class="actions" onclick={(e) => e.stopPropagation()}>{@render actions()}</span>
    {/if}
  </header>
  {#if isOpen}
    <div class="body">{@render children()}</div>
  {/if}
</section>

<style>
  .panel {
    border-bottom: 1px solid var(--line);
  }
  header {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 10px;
    color: var(--text);
  }
  header:hover {
    background: var(--bg-2);
  }
  .title {
    font-weight: 600;
    font-size: 11.5px;
    letter-spacing: 0.02em;
  }
  .caret {
    color: var(--dim);
    font-size: 9px;
    transition: transform 0.1s;
    width: 8px;
  }
  .caret.open {
    transform: rotate(90deg);
  }
  .body {
    padding: 2px 12px 10px;
  }
  .actions {
    display: flex;
    gap: 4px;
  }
</style>
