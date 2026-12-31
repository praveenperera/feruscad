const EVIDENCE = /\s*\[evidence:[^\]]*\]/g;
const VERDICT = /^(holds|warns|fails|not_clear)\s+([a-z-]+)(?::([^:]+))?:\s*(.*)$/;

function readLines(text) {
  return text.split("\n").flatMap((line) => {
    const found = VERDICT.exec(line.trim().replace(EVIDENCE, ""));
    return found ? [{ verdict: found[1], kind: found[2], part: found[3] ?? "", detail: found[4] }] : [];
  });
}

/** What the checks of a build say. `inWords` puts a line that needs attention in the words of somebody who prints and does not read logs */
export function readVerdicts(summary, inWords) {
  const lines = readLines(summary.check_text ?? "");
  const told = (...verdicts) => lines.filter((line) => verdicts.includes(line.verdict)).map(inWords);
  const failed = told("fails", "not_clear");
  const errors = (summary.errors ?? []).filter(Boolean).map((error) => error.split("\n")[0].replace(/^error(?:\[\w+\])?:\s*/, ""));
  return {
    lines,
    /** Whether a check ran, and holds for everything that it looked at */
    holds: (kind) => {
      const own = lines.filter((line) => line.kind === kind);
      return own.length > 0 && own.every((line) => line.verdict === "holds");
    },
    problems: failed.length > 0 ? failed : errors,
    warnings: told("warns"),
  };
}
