// For the controls of a drive: the shipped Worker with one or more rules broken, as esbuild bundles it. No file is changed.
import { readFileSync } from "node:fs";

/** One of esbuild's plugins. Each edit is [the end of a source file's path, expression that occurs once in it, replacement]. */
export const patching = (label, edits) => ({
  name: `patch-${label}`,
  setup(build) {
    const applied = new Set();
    build.onLoad({ filter: /\.tsx?$/ }, ({ path: found }) => {
      const matching = edits.map((edit, index) => [index, edit]).filter(([, [path]]) => found.endsWith("/" + path));
      if (!matching.length) return undefined;
      let source = readFileSync(found, "utf8");
      for (const [index, [, before, after]] of matching) {
        if (source.split(before).length !== 2) throw new Error(`stale mutation ${label}[${index}]`);
        source = source.replace(before, () => after);
        applied.add(index);
      }
      return { contents: source, loader: found.endsWith("x") ? "tsx" : "ts" };
    });
    build.onEnd(() => {
      if (applied.size !== edits.length) throw new Error("nothing was broken for " + label);
    });
  },
});

/** Single-edit convenience wrapper. */
export const breaking = (fault, edit) => patching(fault, [edit]);
