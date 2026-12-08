import { Topic } from "./api";

const collator = new Intl.Collator("ru", { numeric: true, sensitivity: "base" });

/** Дочерние папки по id родителя (null — верхний уровень), отсортированные по имени. */
export function childrenMap(topics: Topic[]): Map<number | null, Topic[]> {
  const ids = new Set(topics.map((t) => t.id));
  const map = new Map<number | null, Topic[]>();
  for (const t of topics) {
    const parent = t.parent_id != null && ids.has(t.parent_id) ? t.parent_id : null;
    const list = map.get(parent) ?? [];
    list.push(t);
    map.set(parent, list);
  }
  for (const list of map.values()) list.sort((a, b) => collator.compare(a.name, b.name));
  return map;
}

/** Все папки в порядке дерева с глубиной: для выпадающих списков «Переместить в…». */
export function flatTree(topics: Topic[]): { topic: Topic; depth: number }[] {
  const kids = childrenMap(topics);
  const out: { topic: Topic; depth: number }[] = [];
  const walk = (parent: number | null, depth: number) => {
    for (const t of kids.get(parent) ?? []) {
      out.push({ topic: t, depth });
      if (depth < 32) walk(t.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}

/** Папка и все вложенные в неё. */
export function subtree(topics: Topic[], id: number): Set<number> {
  const kids = childrenMap(topics);
  const out = new Set<number>();
  const stack = [id];
  while (stack.length) {
    const cur = stack.pop()!;
    if (out.has(cur)) continue;
    out.add(cur);
    for (const c of kids.get(cur) ?? []) stack.push(c.id);
  }
  return out;
}

export function indentName(name: string, depth: number): string {
  return "   ".repeat(depth) + (depth ? "└ " : "") + name;
}

/** Опции <select> со всеми папками деревом. */
export function FolderOptions({ topics }: { topics: Topic[] }) {
  return (
    <>
      {flatTree(topics).map(({ topic, depth }) => (
        <option key={topic.id} value={topic.id}>
          {indentName(topic.name, depth)}
        </option>
      ))}
    </>
  );
}
