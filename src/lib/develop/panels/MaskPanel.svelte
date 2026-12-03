<script lang="ts">
  import Slider from "../../components/Slider.svelte";
  import AddMenu from "./AddMenu.svelte";
  import { dev, preview, commit } from "../dev.svelte";
  import { defaultLocal, compLabel, newMaskId, type MaskComp } from "../../edits";

  const m = $derived(dev.activeMask >= 0 ? dev.edits.masks[dev.activeMask] : null);
  const c = $derived(m && dev.activeComp >= 0 ? (m.comps[dev.activeComp] ?? null) : null);
  const icon: Record<string, string> = { linear: "▤", radial: "◎", brush: "✎", ai: "✦" };
  const modeIcon: Record<string, string> = { add: "+", subtract: "−", intersect: "∩" };
  const modeName: Record<string, string> = { add: "Hinzufügen", subtract: "Subtrahieren", intersect: "Schnittmenge" };

  let renaming = $state(-1);
  let nameText = $state("");

  function selectMask(i: number) {
    if (dev.activeMask === i) {
      dev.activeMask = -1;
      dev.activeComp = -1;
    } else {
      dev.activeMask = i;
      dev.activeComp = 0;
    }
    dev.addMode = null;
  }
  function removeMask(i: number) {
    dev.edits.masks.splice(i, 1);
    dev.activeMask = -1;
    dev.activeComp = -1;
    preview();
    commit("Maske gelöscht");
  }
  function duplicate(i: number) {
    const copy = structuredClone($state.snapshot(dev.edits.masks[i]));
    copy.id = newMaskId();
    copy.name += " Kopie";
    copy.comps.forEach((k) => (k.id = newMaskId()));
    dev.edits.masks.push(copy);
    dev.activeMask = dev.edits.masks.length - 1;
    dev.activeComp = 0;
    preview();
    commit("Maske dupliziert");
  }
  function toggleVisible(i: number) {
    dev.edits.masks[i].visible = !dev.edits.masks[i].visible;
    preview();
    commit(dev.edits.masks[i].visible ? "Maske eingeblendet" : "Maske ausgeblendet");
  }
  function invertMask(i: number) {
    for (const k of dev.edits.masks[i].comps) k.invert = !k.invert;
    preview();
    commit("Maske umgekehrt");
  }
  function cycleMode(comp: MaskComp, idx: number) {
    if (idx === 0) return; // the first component always adds
    comp.mode = comp.mode === "add" ? "subtract" : comp.mode === "subtract" ? "intersect" : "add";
    preview();
    commit(`Komponente: ${modeName[comp.mode]}`);
  }
  function removeComp(mi: number, ci: number) {
    const mask = dev.edits.masks[mi];
    mask.comps.splice(ci, 1);
    if (!mask.comps.length) {
      removeMask(mi);
      return;
    }
    mask.comps[0].mode = "add";
    dev.activeComp = Math.min(ci, mask.comps.length - 1);
    preview();
    commit("Komponente gelöscht");
  }
  function startRename(i: number) {
    renaming = i;
    nameText = dev.edits.masks[i].name;
  }
  function finishRename() {
    if (renaming >= 0 && nameText.trim()) {
      dev.edits.masks[renaming].name = nameText.trim();
      commit("Maske umbenannt");
    }
    renaming = -1;
  }
  function resetAdj() {
    if (!m) return;
    m.adj = defaultLocal();
    preview();
    commit("Maskeneinstellungen zurückgesetzt");
  }
  const done = (k: string) => () => commit(`Maske: ${k}`);
</script>

<div class="masks">
  <div class="head row">
    <span class="section-title">Masken</span>
    <span class="grow"></span>
    <AddMenu label="Neue Maske" mode={null} primary />
  </div>

  {#if dev.addMode}
    <div class="hint">{modeName[dev.addMode]}: Form im Bild aufziehen bzw. malen · <button class="ghost tiny" onclick={() => { dev.addMode = null; dev.tool = "none"; }}>Abbrechen</button></div>
  {/if}

  <div class="list">
    {#each dev.edits.masks as mask, i (mask.id)}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="mask" class:on={i === dev.activeMask} class:hidden={!mask.visible} onclick={() => selectMask(i)}>
        <span class="caret" class:open={i === dev.activeMask}>▸</span>
        {#if renaming === i}
          <!-- svelte-ignore a11y_autofocus -->
          <input class="rename" bind:value={nameText} autofocus onclick={(e) => e.stopPropagation()}
            onkeydown={(e) => { e.stopPropagation(); if (e.key === "Enter") finishRename(); if (e.key === "Escape") renaming = -1; }}
            onblur={finishRename} />
        {:else}
          <span class="name" ondblclick={(e) => { e.stopPropagation(); startRename(i); }} title="Doppelklick: umbenennen">{mask.name}</span>
        {/if}
        <button class="ghost x" title={mask.visible ? "Ausblenden" : "Einblenden"} onclick={(e) => { e.stopPropagation(); toggleVisible(i); }}>{mask.visible ? "◉" : "○"}</button>
        <button class="ghost x" title="Umkehren" onclick={(e) => { e.stopPropagation(); invertMask(i); }}>◐</button>
        <button class="ghost x" title="Duplizieren" onclick={(e) => { e.stopPropagation(); duplicate(i); }}>⧉</button>
        <button class="ghost x" title="Löschen (Entf)" onclick={(e) => { e.stopPropagation(); removeMask(i); }}>✕</button>
      </div>
      {#if i === dev.activeMask}
        {#each mask.comps as comp, ci (comp.id)}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="comp" class:on={ci === dev.activeComp} onclick={() => { dev.activeComp = ci; dev.tool = "none"; }}>
            <button class="ghost mode" class:sub={comp.mode === "subtract"} title={ci === 0 ? "Erste Komponente" : `${modeName[comp.mode]} (klicken zum Wechseln)`}
              onclick={(e) => { e.stopPropagation(); cycleMode(comp, ci); }}>{modeIcon[comp.mode]}</button>
            <span class="ic">{icon[comp.type]}</span>
            <span class="name">{compLabel(comp)}</span>
            {#if comp.invert}<span class="dim">inv.</span>{/if}
            <button class="ghost x" title="Umkehren" onclick={(e) => { e.stopPropagation(); comp.invert = !comp.invert; preview(); commit("Komponente umgekehrt"); }}>◐</button>
            <button class="ghost x" title="Komponente löschen" onclick={(e) => { e.stopPropagation(); removeComp(i, ci); }}>✕</button>
          </div>
        {/each}
        <div class="adders">
          <AddMenu label="Hinzufügen" mode="add" />
          <AddMenu label="Subtrahieren" mode="subtract" />
          <AddMenu label="Schnittmenge" mode="intersect" />
        </div>
      {/if}
    {:else}
      <div class="dim empty">Noch keine Masken. „Neue Maske" wählen – z. B. Himmel oder Motiv per KI.</div>
    {/each}
  </div>

  {#if m}
    <div class="opts">
      <label><input type="checkbox" bind:checked={dev.showOverlay} onchange={preview} /> Überlagerung (O)</label>
    </div>
    <Slider label="Betrag" bind:value={m.amount} min={0} max={100} def={100} oninput={preview} onchange={done("Betrag")} />
    {#if c?.type === "radial"}
      <Slider label="Weiche Kante" bind:value={c.feather} min={0} max={100} def={50} oninput={preview} onchange={done("Weiche Kante")} />
    {/if}
    {#if dev.tool === "brush" || c?.type === "brush"}
      <div class="sub">Pinsel</div>
      <div class="row brushmode">
        <button class="ghost tiny" class:on={!dev.brush.erase} onclick={() => (dev.brush.erase = false)}>Malen</button>
        <button class="ghost tiny" class:on={dev.brush.erase} onclick={() => (dev.brush.erase = true)}>Radieren (Alt)</button>
      </div>
      <Slider label="Größe" value={Math.round(dev.brush.size * 1000)} min={3} max={400} def={40} sign={false} oninput={(v) => (dev.brush.size = v / 1000)} />
      <Slider label="Weiche Kante" value={Math.round(dev.brush.feather * 100)} min={0} max={100} def={60} sign={false} oninput={(v) => (dev.brush.feather = v / 100)} />
      <Slider label="Fluss" value={Math.round(dev.brush.flow * 100)} min={1} max={100} def={100} sign={false} oninput={(v) => (dev.brush.flow = v / 100)} />
    {/if}

    <div class="sub row">Einstellungen <span class="grow"></span><button class="ghost tiny" onclick={resetAdj}>Zurücksetzen</button></div>
    <Slider label="Temperatur" bind:value={m.adj.temp} min={-100} max={100} gradient="linear-gradient(90deg,#5b74a8,#9e9e9e 50%,#c7a748)" oninput={preview} onchange={done("Temperatur")} />
    <Slider label="Tönung" bind:value={m.adj.tint} min={-100} max={100} gradient="linear-gradient(90deg,#5d9a5a,#9e9e9e 50%,#a65a9a)" oninput={preview} onchange={done("Tönung")} />
    <Slider label="Belichtung" bind:value={m.adj.exposure} min={-4} max={4} step={0.01} decimals={2} oninput={preview} onchange={done("Belichtung")} />
    <Slider label="Kontrast" bind:value={m.adj.contrast} min={-100} max={100} oninput={preview} onchange={done("Kontrast")} />
    <Slider label="Lichter" bind:value={m.adj.highlights} min={-100} max={100} oninput={preview} onchange={done("Lichter")} />
    <Slider label="Tiefen" bind:value={m.adj.shadows} min={-100} max={100} oninput={preview} onchange={done("Tiefen")} />
    <Slider label="Struktur" bind:value={m.adj.texture} min={-100} max={100} oninput={preview} onchange={done("Struktur")} />
    <Slider label="Klarheit" bind:value={m.adj.clarity} min={-100} max={100} oninput={preview} onchange={done("Klarheit")} />
    <Slider label="Dunst entf." bind:value={m.adj.dehaze} min={-100} max={100} oninput={preview} onchange={done("Dunst")} />
    <Slider label="Sättigung" bind:value={m.adj.saturation} min={-100} max={100} oninput={preview} onchange={done("Sättigung")} />
  {/if}
</div>

<style>
  .masks {
    padding: 6px 12px 10px;
    border-bottom: 1px solid var(--line);
  }
  .head {
    margin-bottom: 6px;
  }
  .hint {
    font-size: 11px;
    color: var(--text-2);
    background: var(--bg-2);
    padding: 4px 6px;
    border-radius: 3px;
    margin-bottom: 6px;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin-bottom: 8px;
  }
  .mask,
  .comp {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 3px 6px;
    border-radius: 3px;
  }
  .mask {
    background: var(--bg-2);
  }
  .mask:hover,
  .comp:hover {
    background: var(--hover);
  }
  .mask.on {
    background: var(--sel);
    color: var(--hi);
  }
  .mask.hidden .name {
    color: var(--dim);
  }
  .comp {
    padding-left: 18px;
    color: var(--text-2);
  }
  .comp.on {
    background: #33353a;
    color: var(--hi);
  }
  .caret {
    font-size: 9px;
    color: var(--dim);
    transition: transform 0.1s;
  }
  .caret.open {
    transform: rotate(90deg);
  }
  .ic {
    width: 14px;
    text-align: center;
  }
  .mode {
    width: 18px;
    padding: 0;
    font-weight: 600;
    color: var(--text);
  }
  .mode.sub {
    color: #d08a84;
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rename {
    flex: 1;
    padding: 0 4px;
    height: 18px;
  }
  .x {
    padding: 0 4px;
    color: var(--dim);
  }
  .x:hover {
    color: var(--hi);
  }
  .adders {
    display: flex;
    gap: 2px;
    padding: 4px 0 2px 18px;
    flex-wrap: wrap;
  }
  .empty {
    padding: 4px 2px;
    font-size: 11px;
  }
  .opts {
    display: flex;
    gap: 14px;
    margin-bottom: 4px;
  }
  .opts label {
    display: flex;
    align-items: center;
  }
  .sub {
    color: var(--dim);
    font-size: 10.5px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    margin: 8px 0 2px;
  }
  .brushmode {
    gap: 2px;
    margin-bottom: 2px;
  }
</style>
