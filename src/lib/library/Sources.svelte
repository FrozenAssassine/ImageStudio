<script lang="ts">
  import { app, baseName, fmtDate, syncFolder, syncImport, openMergeDialog, type Source } from "../state.svelte";

  const MONTHS = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];

  const counts = $derived.by(() => {
    let picks = 0, edited = 0, last = 0;
    const lastId = app.imports[0]?.id;
    const folders = new Map<string, number>();
    const years = new Map<string, Map<string, Map<string, number>>>();
    for (const p of app.photos) {
      if (p.flag === 1) picks++;
      if (p.edited) edited++;
      if (p.importId === lastId) last++;
      folders.set(p.folder, (folders.get(p.folder) ?? 0) + 1);
      const ct = p.captureTime;
      if (ct) {
        const y = ct.slice(0, 4), m = ct.slice(0, 7), d = ct.slice(0, 10);
        if (!years.has(y)) years.set(y, new Map());
        const ym = years.get(y)!;
        if (!ym.has(m)) ym.set(m, new Map());
        const md = ym.get(m)!;
        md.set(d, (md.get(d) ?? 0) + 1);
      }
    }
    return { picks, edited, last, folders, years };
  });

  // imports grouped by day
  const importDays = $derived.by(() => {
    const days = new Map<string, typeof app.imports>();
    for (const i of app.imports) {
      const d = i.startedAt.slice(0, 10);
      if (!days.has(d)) days.set(d, []);
      days.get(d)!.push(i);
    }
    return [...days.entries()];
  });

  let openYears = $state<Record<string, boolean>>({});
  let openMonths = $state<Record<string, boolean>>({});
  let showFolders = $state(false);
  let showDates = $state(true);
  let showImports = $state(true);

  function sel(s: Source) {
    app.source = s;
  }
  function is(s: Source) {
    return JSON.stringify(s) === JSON.stringify(app.source);
  }
  function sum(m: Map<string, any>): number {
    let n = 0;
    for (const v of m.values()) n += typeof v === "number" ? v : sum(v);
    return n;
  }
  const today = new Date().toISOString().slice(0, 10);
  function dayLabel(d: string) {
    if (d === today) return "Heute";
    const y = new Date(Date.now() - 864e5).toISOString().slice(0, 10);
    if (d === y) return "Gestern";
    return fmtDate(d, false);
  }
</script>

<div class="sources scroll">
  <div class="group">
    <div class="head"><span class="section-title">Katalog</span></div>
    <button class="item" class:on={is({ kind: "all" })} onclick={() => sel({ kind: "all" })}>
      <span>Alle Fotos</span><span class="n">{app.photos.length}</span>
    </button>
    <button class="item" class:on={is({ kind: "last" })} onclick={() => sel({ kind: "last" })}>
      <span>Letzter Import</span><span class="n">{counts.last}</span>
    </button>
    <button class="item" class:on={is({ kind: "picks" })} onclick={() => sel({ kind: "picks" })}>
      <span>Markiert (Picks)</span><span class="n">{counts.picks}</span>
    </button>
    <button class="item" class:on={is({ kind: "edited" })} onclick={() => sel({ kind: "edited" })}>
      <span>Bearbeitet</span><span class="n">{counts.edited}</span>
    </button>
  </div>

  <div class="group">
    <button class="head toggle" onclick={() => (showImports = !showImports)}>
      <span class="caret" class:open={showImports}>▸</span><span class="section-title">Importe</span>
    </button>
    {#if showImports}
      {#each importDays as [day, list]}
        <button class="item" class:on={is({ kind: "day", day })} onclick={() => sel({ kind: "day", day })}>
          <span>{dayLabel(day)}</span><span class="n">{list.reduce((a, b) => a + b.count, 0)}</span>
        </button>
        {#each list as imp}
          <div class="row-entry sub" class:on={is({ kind: "import", id: imp.id })}>
            <button
              class="item-btn"
              onclick={() => sel({ kind: "import", id: imp.id })}
              title={imp.source}
            >
              <span class="ellip">{imp.startedAt.slice(11, 16)} · {baseName(imp.source)}</span><span class="n">{imp.count}</span>
            </button>
            <button
              class="sync-btn"
              title="Importe kombinieren (mit anderem Import zusammenführen)"
              aria-label="Import zusammenführen"
              onclick={(e) => { e.stopPropagation(); openMergeDialog(imp); }}
            >⮀</button>
            <button
              class="sync-btn"
              title="Import-Quellordner neu laden (nach neuen Fotos suchen)"
              aria-label="Import-Quelle neu laden"
              onclick={(e) => { e.stopPropagation(); syncImport(imp.id); }}
            >⟳</button>
          </div>
        {/each}
      {:else}
        <div class="empty">Noch keine Importe</div>
      {/each}
    {/if}
  </div>

  <div class="group">
    <button class="head toggle" onclick={() => (showDates = !showDates)}>
      <span class="caret" class:open={showDates}>▸</span><span class="section-title">Aufnahmedatum</span>
    </button>
    {#if showDates}
      {#each [...counts.years.entries()].sort((a, b) => b[0].localeCompare(a[0])) as [y, months]}
        <button class="item" class:on={is({ kind: "capture", prefix: y })} onclick={() => { sel({ kind: "capture", prefix: y }); openYears[y] = !openYears[y]; }}>
          <span><span class="caret" class:open={openYears[y]}>▸</span> {y}</span><span class="n">{sum(months)}</span>
        </button>
        {#if openYears[y]}
          {#each [...months.entries()].sort((a, b) => b[0].localeCompare(a[0])) as [m, days]}
            <button class="item sub" class:on={is({ kind: "capture", prefix: m })} onclick={() => { sel({ kind: "capture", prefix: m }); openMonths[m] = !openMonths[m]; }}>
              <span><span class="caret" class:open={openMonths[m]}>▸</span> {MONTHS[Number(m.slice(5, 7)) - 1]}</span><span class="n">{sum(days)}</span>
            </button>
            {#if openMonths[m]}
              {#each [...days.entries()].sort((a, b) => b[0].localeCompare(a[0])) as [d, n]}
                <button class="item sub2" class:on={is({ kind: "capture", prefix: d })} onclick={() => sel({ kind: "capture", prefix: d })}>
                  <span>{fmtDate(d, false)}</span><span class="n">{n}</span>
                </button>
              {/each}
            {/if}
          {/each}
        {/if}
      {/each}
    {/if}
  </div>

  <div class="group">
    <button class="head toggle" onclick={() => (showFolders = !showFolders)}>
      <span class="caret" class:open={showFolders}>▸</span><span class="section-title">Ordner</span>
    </button>
    {#if showFolders}
      {#each [...counts.folders.entries()].sort((a, b) => a[0].localeCompare(b[0])) as [f, n]}
        <div class="row-entry" class:on={is({ kind: "folder", folder: f })}>
          <button class="item-btn" onclick={() => sel({ kind: "folder", folder: f })} title={f}>
            <span class="ellip">{baseName(f)}</span><span class="n">{n}</span>
          </button>
          <button
            class="sync-btn"
            title="Ordner neu laden (nach neuen Fotos suchen)"
            aria-label="Ordner neu laden"
            onclick={(e) => { e.stopPropagation(); syncFolder(f); }}
          >⟳</button>
        </div>
      {/each}
    {/if}
  </div>
</div>

<style>
  .sources {
    flex: 1;
    padding: 6px 0 20px;
  }
  .group {
    margin-bottom: 10px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 4px 12px;
    width: 100%;
    background: transparent;
    text-align: left;
  }
  .head.toggle:hover {
    background: transparent;
  }
  .item {
    display: flex;
    justify-content: space-between;
    align-items: center;
    width: 100%;
    background: transparent;
    border-radius: 0;
    padding: 3px 12px 3px 20px;
    text-align: left;
    gap: 8px;
    color: var(--text);
  }
  .item.sub {
    padding-left: 32px;
    color: var(--text-2);
  }
  .item.sub2 {
    padding-left: 46px;
    color: var(--text-2);
  }
  .item.on {
    background: var(--sel);
    color: var(--hi);
  }
  .n {
    color: var(--dim);
    font-variant-numeric: tabular-nums;
    font-size: 11px;
  }
  .ellip {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .caret {
    display: inline-block;
    color: var(--dim);
    font-size: 9px;
    transition: transform 0.1s;
  }
  .caret.open {
    transform: rotate(90deg);
  }
  .empty {
    padding: 2px 20px;
    color: var(--dim);
  }
  .row-entry {
    display: flex;
    align-items: center;
    position: relative;
    padding-right: 6px;
  }
  .row-entry.on {
    background: var(--sel);
  }
  .row-entry .item-btn {
    flex: 1;
    display: flex;
    justify-content: space-between;
    align-items: center;
    background: transparent;
    border-radius: 0;
    padding: 3px 6px 3px 20px;
    text-align: left;
    gap: 8px;
    color: var(--text);
    min-width: 0;
  }
  .row-entry.sub .item-btn {
    padding-left: 32px;
    color: var(--text-2);
  }
  .row-entry.on .item-btn {
    color: var(--hi);
  }
  .row-entry .sync-btn {
    display: none;
    background: transparent;
    border: none;
    color: var(--dim);
    font-size: 13px;
    font-weight: bold;
    padding: 0 4px;
    cursor: pointer;
    line-height: 1;
    border-radius: 3px;
  }
  .row-entry:hover .sync-btn,
  .row-entry.on .sync-btn {
    display: inline-block;
  }
  .row-entry .sync-btn:hover {
    color: var(--hi);
    background: var(--panel);
  }
</style>
