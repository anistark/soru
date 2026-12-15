// The web terminal's view of `src/_data/cli.json`: each command's rows (arguments, options,
// global options, --help), its usage line, its help text in clap's layout, and what it prints.

export type Choice = { value: string; about: string };

export type Param = {
  /** An argument's name (`DIR`). */
  name?: string;
  /** An argument the command can't run without (`<SHELL>`, not `[DIR]`). */
  required?: boolean;
  /** An option's long and short flags (`--message`, `-m`). */
  long?: string;
  short?: string;
  /** The placeholder of an option's value (`MESSAGE`). */
  value?: string;
  choices?: Choice[];
  default?: string;
  /** What goes on the command line: an argument's value, or an option's. */
  sample?: string;
  /** Switched on when the command opens. */
  on?: boolean;
  /** The line clap prints, word for word (`tests/docs.rs` checks it against the binary). */
  about: string;
  /** The longer explanation, as markdown. */
  detail?: string;
  see?: { url: string; title: string };
};

export type Output = { when: string[]; exit: number; lines: string[] };

export type Command = {
  name: string;
  root?: boolean;
  about: string;
  detail?: string;
  see?: { url: string; title: string };
  args?: Param[];
  options?: Param[];
  outputs?: Output[];
};

export type Cli = { global: Param[]; help: Param; commands: Command[] };

export type Row = Param & { id: string; kind: "arg" | "option"; group: string; label: string };

const id = (p: Param) => p.long ?? p.name!;

const arg = (p: Param) => (p.required ? `<${p.name}>` : `[${p.name}]`);

const label = (p: Param) =>
  p.name ? arg(p) : `${p.short ? `${p.short}, ` : ""}${p.long}${p.value ? ` <${p.value}>` : ""}`;

const row = (kind: Row["kind"], group: string) => (p: Param): Row => ({ ...p, id: id(p), kind, group, label: label(p) });

/** A command's rows, in the order they go on the command line. The root has no use for the
 *  global options on their own, so it lists only its own. */
export function rows(cmd: Command, cli: Cli): Row[] {
  return [
    ...(cmd.args ?? []).map(row("arg", "arguments")),
    ...(cmd.options ?? []).map(row("option", "options")),
    ...(cmd.root ? [] : cli.global).map(row("option", "global options")),
    row("option", cmd.root ? "options" : "global options")(cli.help),
  ];
}

export const invocation = (cmd: Command) => (cmd.root ? "soru" : `soru ${cmd.name}`);

export function usage(cmd: Command): string {
  const args = (cmd.args ?? []).map((a) => ` ${arg(a)}`).join("");
  return `${invocation(cmd)} [OPTIONS]${cmd.root ? " <COMMAND>" : args}`;
}

/** `--help` for a command, laid out as clap lays it out. */
export function help(cmd: Command, cli: Cli): string {
  const entry = (p: Param) => {
    const lines = [`${p.short ? `  ${p.short}, ` : p.name ? "  " : "      "}${label(p).replace(/^-\w, /, "")}`, `          ${p.about}`];
    const described = p.choices?.some((c) => c.about);
    if (p.choices && described) {
      const width = Math.max(...p.choices.map((c) => c.value.length)) + 1;
      lines.push("", "          Possible values:");
      for (const c of p.choices) lines.push(`          - ${`${c.value}:`.padEnd(width)} ${c.about}`);
    } else if (p.choices) {
      // Values with nothing to say about them go on one line, as clap prints them.
      lines.push("", `          [possible values: ${p.choices.map((c) => c.value).join(", ")}]`);
    }
    if (described && p.default) lines.push("", `          [default: ${p.default}]`);
    return lines.join("\n");
  };
  const out = [cmd.about, "", `Usage: ${usage(cmd)}`];
  if (cmd.root) {
    // `self update` is listed as `self`, as clap lists a command that has commands of its own.
    const subs = cli.commands.filter((c) => !c.root).map((c) => ({ name: c.name.split(" ")[0], about: c.about }));
    const width = Math.max(...subs.map((c) => c.name.length));
    out.push("", "Commands:", ...subs.map((c) => `  ${c.name.padEnd(width)}  ${c.about}`));
  }
  if (cmd.args?.length) out.push("", "Arguments:", cmd.args.map(entry).join("\n\n"));
  const options = [...(cmd.options ?? []), ...cli.global, cli.help];
  out.push("", "Options:", options.map(entry).join("\n\n"));
  return out.join("\n");
}

const banner = (version: string) =>
  [
    ` ▄▄▄  ▄▄  ▄ ▄▄ ▄  ▄   soru ${version}`,
    "▀▄▄  █  █ █▀   █  █   push a folder into any git repo",
    "▄▄▄▀ ▀▄▄▀ █    ▀▄▄█   at an exact path, without cloning it",
  ].join("\n");

/** What a command prints, most specific case first: `--help`, then the cases in cli.json.
 *  The root prints its help (under the wordmark) when it's run bare, and exits 2. */
export function outputs(cmd: Command, cli: Cli, site: { version: string; url: string }): { when: string; exit: number; text: string }[] {
  const text = cmd.root
    ? `${banner(site.version)}\n\n${help(cmd, cli).split("\n").slice(2).join("\n")}\n\nDocs: ${site.url}`
    : help(cmd, cli);
  const cases = (cmd.outputs ?? []).map((o) => ({
    when: o.when.join(" "),
    exit: o.exit,
    text: o.lines.join("\n").replaceAll("{version}", site.version),
  }));
  return [{ when: "--help", exit: 0, text }, ...cases, ...(cmd.root ? [{ when: "", exit: 2, text }] : [])];
}
