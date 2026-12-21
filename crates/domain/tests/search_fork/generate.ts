// Regenerates `ranking.json`: the fork's own `searchSpace` results over a
// pseudo-random corpus (BM25F scores, the 500-row candidate cap, phrases,
// Markdown plain text), for `search_ranking.rs` to replay against ours.
//
// The fork is only read: this file is bundled with the fork's esbuild into
// a scratch directory and run with node.
//
//   FORK=~/local/projects/Ido
//   NODE_PATH=$FORK/apps/slices/node_modules \
//   $FORK/node_modules/.pnpm/esbuild@0.25.12/node_modules/esbuild/bin/esbuild \
//     generate.ts --bundle --platform=node --format=cjs \
//     --alias:@=$FORK/apps/slices/src --outfile=$SCRATCH/search-golden.cjs
//   node $SCRATCH/search-golden.cjs > ranking.json
//
// The imports below reach the fork's sources through the `@` alias.
import * as hyperdb from "@will-be-done/hyperdb";
import { BptreeInmemDriver } from "@will-be-done/hyperdb/drivers/inmemory";
import { dbIdTrait } from "@/traits";
import { installSearchIndexHooks, searchSpace } from "@/space/search";
import { createProjectSection, createTaskInSection } from "@/space/projectSections";
import { registeredSpaceSyncableTables } from "@/space/syncMap";
import { searchIndexTables, searchQueueTable, spaceMigrationsTable } from "@/space/tables";

const { DB, SubscribableDB, selectSync, syncDispatch } = hyperdb;
// HyperDB's synchronous runner for a database operation.
const runOp = hyperdb["exec" + "Sync" as "execSync"];

// mulberry32: a small deterministic generator.
let seed = 20261220;
const random = () => {
  seed |= 0;
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const pick = <T>(items: T[]): T => items[Math.floor(random() * items.length)]!;

const words = [
  "car", "cart", "cardigan", "carpet", "care", "career", "Car",
  "report", "review", "read", "rest", "repair", "red", "rent", "reply", "recipe",
  "milk", "millet", "mill", "MILK", "eggs", "bread", "butter",
  "2024", "20", "2025年", "plan", "planning", "planet",
  "café", "naïve", "résumé", "Ἀθῆναι", "Ёлка", "дом",
  "東京都", "京都", "東京", "北京烤鸭", "ありがとう", "カタカナ", "ｶﾀｶﾅ",
  "서울", "맛집", "목록", "นมสด", "ซื้อ",
  "groceries", "grocery", "list", "today", "tomorrow", "quarterly",
];
const markdown = [
  (w: string) => `**${w}**`,
  (w: string) => `*${w}*`,
  (w: string) => `[${w}](https://example.com/report/${w})`,
  (w: string) => `\`${w}\``,
  (w: string) => `~~${w}~~`,
  (w: string) => `\n\n# ${w}\n\n`,
  (w: string) => `\n\n1. ${w}\n2. item\n\n`,
  (w: string) => `\n\n> ${w}\n\n`,
  (w: string) => `![${w}](https://example.com/${w}.png)`,
  (w: string) => w,
];
const phrase = (min: number, max: number, styled: boolean) => {
  const n = min + Math.floor(random() * (max - min + 1));
  const out: string[] = [];
  for (let i = 0; i < n; i++) {
    const w = pick(words);
    out.push(styled && random() < 0.3 ? pick(markdown)(w) : w);
  }
  return out.join(random() < 0.2 ? ", " : " ");
};

const spaceId = "a0000000-0000-4000-8000-000000000001";
const db = new SubscribableDB(new DB(new BptreeInmemDriver(), { traits: [dbIdTrait("space", spaceId)] }));
runOp(db.loadTables([...registeredSpaceSyncableTables, ...searchIndexTables, searchQueueTable, spaceMigrationsTable]));
installSearchIndexHooks(db);
syncDispatch(db, createProjectSection({ position: "append", sectionDraft: { id: "section", title: "Section", projectId: "project" } }));

const count = 900;
// Distinct creation times in a shuffled order, so recency never ties.
const order = Array.from({ length: count }, (_, i) => i);
for (let i = count - 1; i > 0; i--) {
  const j = Math.floor(random() * (i + 1));
  [order[i], order[j]] = [order[j]!, order[i]!];
}
const tasks = [];
for (let i = 0; i < count; i++) {
  const id = `0190f5a4-0000-7000-8000-${i.toString(16).padStart(12, "0")}`;
  const task = {
    id,
    title: phrase(1, 5, random() < 0.3),
    content: random() < 0.4 ? phrase(1, 14, true) : "",
    state: random() < 0.2 ? ("done" as const) : ("todo" as const),
    createdAt: 1_700_000_000_000 + order[i]! * 1000,
  };
  tasks.push(task);
  syncDispatch(db, createTaskInSection({ projectSectionId: "section", position: "append", taskAttrs: task }));
}

const queries = [
  "car", "Car", "ca", "c", "cardigan", "carp", "re", "rep", "report", "review read",
  "re car", "car re", "milk", "mil", "MILK eggs", "eggs milk bread", "20", "2024", "2025",
  "年", "plan", "plan 20", "cafe", "naive", "resume", "αθη", "елка", "дом",
  "東京都", "東京", "京", "京都", "北京", "烤鸭", "ありがとう", "かたかな", "カタ",
  "서울", "서울 맛집", "맛", "마", "ㅁ", "นมสด", "ซื้อ", "groc", "grocer list",
  "groc tod", "today tomorrow", "quarterly report", "https", "example", "item",
  "list item", "b", "r", "x", " ,. ", "car,red", "red-car",
];
// Each query's whole ranking, as indexes into `tasks` (a smaller limit is a
// prefix of it: the fork sorts, then slices).
const index = new Map(tasks.map((t, i) => [t.id, i]));
const results = [];
for (const query of queries) {
  const hits = selectSync(db, { selector: searchSpace, args: { query, limit: 1000 } });
  results.push({ query, ranking: hits.map((h) => (h.type === "task" ? index.get(h.task.id) : -1)) });
}

process.stdout.write(
  `{"tasks":[\n${tasks.map((t) => JSON.stringify(t)).join(",\n")}\n],\n"queries":[\n${results
    .map((r) => JSON.stringify(r))
    .join(",\n")}\n]}\n`,
);
