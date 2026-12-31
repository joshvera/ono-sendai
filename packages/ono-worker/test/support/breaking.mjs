// For the controls of a drive: the shipped Worker with one rule broken, as esbuild bundles it. No file is changed.
import { readFileSync } from "node:fs";

/** One of esbuild's plugins. A rule is [the end of a source file's path, expression that occurs once in it, replacement]. */
export const breaking = (fault, [path, before, after]) => ({
  name: "break-a-rule",
  setup(build) {
    let isBroken = false;
    build.onLoad({ filter: /\.ts$/ }, ({ path: found }) => {
      if (!found.endsWith("/" + path)) return undefined;
      const source = readFileSync(found, "utf8");
      if (source.split(before).length !== 2) throw new Error("stale mutation " + fault);
      isBroken = true;
      return { contents: source.replace(before, () => after), loader: "ts" };
    });
    build.onEnd(() => {
      if (!isBroken) throw new Error("nothing was broken for " + fault);
    });
  },
});
