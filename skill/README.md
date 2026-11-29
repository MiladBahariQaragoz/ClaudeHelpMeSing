# Coaching skill

`vocal-coach/` is the coaching skill: a folder in the Agent Skills format (`SKILL.md` plus
`references/`). Any agent that reads skills can use it to read the practice logs and write plans
back. It relies only on reading files and running the `vcoach` command.

## Use it

1. Put `vcoach` on your `PATH`:

   ```sh
   cargo install --path crates/vc-cli
   ```

2. Link or copy `skill/vocal-coach/` into your agent's skills folder. For Claude Code, that is
   `~/.claude/skills/vocal-coach`. For other agents, see their documentation.
3. Ask the agent for coaching, for example "How did my singing practice go this week? Plan
   tomorrow's session."

## Keep it in sync

The tests in `crates/vc-drills/tests/skill_refs.rs` and `plan_schema.rs` check that the skill
matches the app:

- every drill is described;
- `references/cues.md` lists exactly the cue catalog (`data/cues/*.toml`);
- no page names a cue id that does not exist;
- the example plan is valid;
- `references/plan.schema.json` agrees with the app's own plan check.

After you change the cue catalog, regenerate the catalog tables in `references/cues.md`.
