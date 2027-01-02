"""What kbench copies from the daemon, the CLI and the router, pinned to their source.

kbench reads what those programs write and predicts what they accept, so it holds copies of their
words and rules. Each row names the module with the copy, the Rust file and the text that must be
there. A row that fails says which copy to look at again; then change the row as well.
"""
from __future__ import annotations

import importlib
import re
import string
import unittest
from pathlib import Path

from kbench import asking, audit, instance, lifecycle, live, precheck, realism, replies, runner, score, turns, web

CLI = "core/src/bin/kastellan-cli/"
NOTEBOOK = "core/src/scheduler/notebook/"
AUDIT = "core/src/scheduler/audit.rs"
CONFIG = "llm-router/src/config.rs"
PYTHON = "core/src/workers/python_exec.rs"


def source(file: str) -> str:
    return (lifecycle.REPO / file).read_text(encoding="utf-8")


def squeezed(text: str) -> str:
    """One space for any white space, and no comment lines, so that a new layout changes nothing."""
    return " ".join(re.sub(r"^\s*//.*$", "", text, flags=re.MULTILINE).split())


def rust(name: str, file: str) -> str:
    """The text of a string constant in the daemon's source."""
    text = re.search(r'const {}: &str =\s*"(.*?)";'.format(name), source(file), re.DOTALL).group(1)
    return re.sub(r"\\\n\s*", "", text)


# (module, Rust file, text). The texts are written out here and not taken from the modules, whose copies
# are compared in the tests below where they have a name.
MIRRORS = (
    # What `ask` says, how it ends and what the other commands are called with.
    ("asking", CLI + "ask.rs", 'eprintln!("ask: submitted task {id} (lane={}); waiting for completion'),
    ("asking", CLI + "ask.rs", '"--classification-floor" =>'),
    # The warning of a floor that was given below the one the question's wording asks for; `ask` writes
    # it to the standard error at the level that is shown when nothing sets another.
    ("realism", CLI + "ask.rs", 'suppressed an elevation the keyword classifier would have made" );'),
    ("realism", CLI + "main.rs", '.with_writer(std::io::stderr) .with_env_filter( '
                                 'tracing_subscriber::EnvFilter::try_from_default_env() '
                                 '.unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")), )'),
    ("asking", CLI + "main.rs", '"ask" =>'),
    ("asking", CLI + "main.rs", '"tasks" => tasks::run_tasks'),
    ("l1", CLI + "main.rs", '"memory" => memory_l1::run_memory'),
    ("asking", CLI + "tasks.rs", '"cancel"'),
    # The end of a task that `tasks cancel` ended: before it began, and while it waited for a person.
    ("asking", AUDIT, '"state": "cancelled", "plan_count": plan_count, "total_llm_calls": 0,'),
    ("asking", AUDIT, '"state": "cancelled", "plan_count": plan_count, "total_llm_calls": Value::Null,'),
    ("l1", CLI + "memory_l1.rs", '"l1" => run_memory_l1'),
    ("l1", CLI + "memory_l1.rs", '"list" => with_runtime("memory l1"'),
    ("l1", CLI + "memory_l1.rs", '"remove" => with_runtime("memory l1"'),
    ("l1", CLI + "memory_l1.rs", '"--all" =>'),
    ("l1", CLI + "memory_l1.rs", '"add" => with_runtime("memory l1", memory_l1_add(&args[1..])),'),
    ("l1", CLI + "memory_l1.rs", 'println!("inserted id={memory_id}");'),
    ("l1", CLI + "memory_l1.rs", 'println!("skipped_duplicate id={memory_id} (body_sha256 already at layer 1)");'),
    ("l1", CLI + "memory_l1.rs", 'println!("{:<8} {:<32} BODY", "ID", "CREATED_AT");'),
    ("l1", CLI + "memory_l1.rs", 'println!("{:<8} {:<32} {}", r.id, r.created_at, r.body);'),
    # What the daemon takes as an L1 line, and how much of L1 it puts into a prompt.
    ("memfacts", "core/src/memory/l1_promote.rs", "pub const L1_MAX_BODY_BYTES: usize = 512;"),
    ("memfacts", "core/src/memory/l1_promote.rs", "trimmed.bytes().any(|b| b < 0x20)"),
    ("memfacts", "core/src/memory/l1_promote.rs", 'const RESERVED_TAG_OPEN: &str = "<l1_insights>";'),
    ("memfacts", "core/src/memory/layers.rs", "pub const L1_DEFAULT_CAP_ROWS: usize = 32;"),
    ("memfacts", "core/src/memory/layers.rs", "pub const L1_DEFAULT_CAP_BYTES: usize = 4096;"),
    # The audit mirror and the rows read from it.
    ("audit", "core/src/audit_mirror.rs", '"audit-{:04}-{:02}-{:02}.jsonl"'),
    ("audit", AUDIT, 'pub const ACTION_TASK_RUNNING: &str = "task.running";'),
    ("audit", AUDIT, 'pub const ACTION_TASK_FINALIZE: &str = "task.finalize";'),
    ("audit", AUDIT, 'json!({ "task_id": task_id, "lane": lane.as_sql(), "plan_count": plan_count, })'),
    ("audit", AUDIT, '"task_id": task_id, "lane": lane.as_sql(), "state": state, "plan_count": stats.plan_count, '
                     '"total_llm_calls": stats.total_llm_calls, "total_dispatch_calls": stats.total_dispatch_calls,'),
    ("audit", "core/src/scheduler/audit/memory_rows.rs", 'ACTION_L1_PROMOTED: &str = "l1.promoted";'),
    ("audit", "core/src/scheduler/audit/memory_rows.rs",
     'ACTION_L1_INJECTION_BLOCKED: &str = "l1.injection_blocked";'),
    ("audit", "core/src/scheduler/inner_loop_audit.rs", 'insert(pool, "agent", "plan.formulate", payload)'),
    ("audit", "core/src/scheduler/inner_loop_audit.rs", 'obj.insert("plan_count".into(),'),
    ("audit", "core/src/scheduler/inner_loop_audit.rs", '"l1_insight".into(),'),
    ("audit", "core/src/scheduler/inner_loop_audit.rs", 'obj.insert("l1_count".into(), serde_json::json!(meta.l1_count));'),
    # What a task used (`audit.usage`): its sifts, its failed planner calls, the pages that were not there.
    ("audit", "core/src/scheduler/notebook/sift/run.rs", 'pub(crate) const ACTION_SIFT_STARTED: &str = "sift.started";'),
    ("audit", "core/src/scheduler/notebook/sift/run.rs", 'pub(crate) const ACTION_SIFT_FINISHED: &str = "sift.finished";'),
    ("audit", "core/src/scheduler/notebook/sift/run.rs", '"sorter_calls": sorter_calls,'),
    ("audit", "core/src/scheduler/notebook/sift/run/rows.rs", '"items": items, "reads": reads,'),
    ("audit", "core/src/scheduler/notebook/sift/run/rows.rs", '("looked_at", json!(counts.looked_at)),'),
    ("audit", "core/src/scheduler/inner_loop/llm_failure.rs",
     'pub(super) const ACTION_FORMULATE_FAILED: &str = "plan.formulate_failed";'),
    ("audit", "workers/web-fetch/src/handler.rs", '"status": outcome.status,'),
    # An answer the daemon wrote itself has a `plan.formulate` row whose author is "code" and whose
    # prompt held nothing: `l1_rendered` leaves it out by the author.
    ("audit", "core/src/scheduler/inner_loop_audit.rs", 'obj.insert("llm_model".into(), serde_json::json!(meta.llm_model));'),
    ("audit", "core/src/scheduler/notebook/partial.rs",
     'llm_model: CODE_AUTHOR.into(), llm_backend: CODE_AUTHOR.into(), latency_ms: 0, retry_count: 0, '
     'assembled_prompt_sha256: String::new(), l0_count: 0, l1_count: 0,'),
    ("audit", "core/src/tool_host/post_process.rs", 'format!("tool:{tool}")'),
    # A failed call's row: `failed_tool_calls` reads the key.
    ("audit", "core/src/tool_host/post_process.rs", 'Err(text) => payload["err"] = serde_json::Value::String'),
    # A task cancelled before it was claimed gets its `task.finalize` row from the CLI.
    ("audit", "core/src/cli_audit/task.rs", "audit::insert(pool, CLI_AUDIT_ACTOR, ACTION_TASK_FINALIZE, payload)"),
    ("lifecycle", AUDIT, 'pub const ACTION_REGISTRY_LOADED: &str = "registry.loaded";'),
    ("lifecycle", "core/src/registry_build.rs", '"worker misconfigured; skipping"'),
    ("lifecycle", "core/src/workers/mail.rs", 'const TOOL_NAME: &str = "mail";'),
    ("lifecycle", "core/src/workers/web_fetch.rs", 'const TOOL_NAME: &str = "web-fetch";'),
    ("lifecycle", "core/src/workers/web_search.rs", 'const TOOL_NAME: &str = "web-search";'),
    ("lifecycle", "core/src/workers/web_research.rs", 'const TOOL_NAME: &str = "web-research";'),
    # A call to a tool of a skill is known by its method: the skill's name, a dot and the rest.
    ("score", "core/src/workers/mail.rs", 'method: "mail.search",'),
    ("score", "core/src/workers/mail.rs", 'method: "mail.get_message",'),
    ("score", "core/src/workers/mail.rs", 'method: "mail.list_messages",'),
    ("score", "core/src/workers/mail.rs", 'method: "mail.get_attachment_text",'),
    ("score", "core/src/workers/web_fetch.rs", 'method: "web.fetch",'),
    ("score", "core/src/workers/web_search.rs", 'method: "web.search",'),
    ("score", "core/src/workers/web_search.rs", 'pub const WEB_SEARCH_BATCH_METHOD: &str = "web.search_batch";'),
    ("score", "core/src/workers/web_research.rs", 'method: "web.research",'),
    ("instance", "core/src/workers/web_fetch.rs", 'const DEFAULT_BIN_NAME: &str = "kastellan-worker-web-fetch";'),
    ("instance", "core/src/workers/web_search.rs", 'const DEFAULT_BIN_NAME: &str = "kastellan-worker-web-search";'),
    ("instance", "core/src/workers/web_research.rs",
     'const DEFAULT_BIN_NAME: &str = "kastellan-worker-web-research";'),
    ("lifecycle", CONFIG, 'read_env("KASTELLAN_LLM_LOCAL_URL")'),
    ("lifecycle", CONFIG, 'read_env("KASTELLAN_LLM_GUARD_URL")'),
    # The live core.
    ("live", "supervisor/src/specs.rs", 'pub const CORE_SERVICE_NAME: &str = "kastellan-core";'),
    ("live", "core/src/install/plan.rs", 'bin_dir: home.join(".local/lib/kastellan")'),
    # How long a stop of the unit may take: the time is spent once before SIGKILL and once after.
    ("live", "supervisor/src/systemd_user/builder.rs", "const DEFAULT_TIMEOUT_STOP_SEC: u32 = 10;"),
    ("live", "supervisor/src/systemd_user/builder.rs",
     'out.push_str(&format!("TimeoutStopSec={}\\n", DEFAULT_TIMEOUT_STOP_SEC));'),
    # The programs and the environment of the instance.
    ("instance", "core/src/workers/mail.rs", '"kastellan-worker-mail"'),
    ("instance", "core/src/worker_lifecycle/force_route.rs", '"kastellan-worker-egress-proxy"'),
    ("pg", "db/src/bin/kastellan-db-init.rs", '"--data-dir" =>'),
    ("pg", "db/src/bin/kastellan-db-init.rs", '"--bin-dir" =>'),
    ("pg", "db/src/bin/kastellan-db-init.rs", '"--username" =>'),
    # How the model is told not to think.
    ("precheck", CONFIG, '"1" | "true" | "yes" | "on" => true, "0" | "false" | "no" | "off" => false,'),
    ("precheck", CONFIG, "disable_thinking: true,"),
    ("precheck", CONFIG, "v.trim().to_ascii_lowercase()"),
    ("precheck", "llm-router/src/thinking.rs", "#[default] ChatTemplateKwargs,"),
    # The Python tool: what it is called, the program that runs it and where the daemon looks for Python.
    ("lifecycle", PYTHON, 'pub(crate) const TOOL_NAME: &str = "python-exec";'),
    ("lifecycle", PYTHON, 'method: "python.exec",'),
    ("instance", PYTHON, 'const DEFAULT_BIN_NAME: &str = "kastellan-worker-python-exec";'),
    ("instance", PYTHON, '#[cfg(not(target_os = "macos"))] pub const PYTHON_CANDIDATES: &[&str] = '
                         '&["/usr/bin/python3", "/usr/local/bin/python3"];'),
    ("instance", PYTHON, '#[cfg(target_os = "macos")] pub const PYTHON_CANDIDATES: &[&str] = &[ '
                         '"/opt/homebrew/bin/python3", "/usr/local/bin/python3", '
                         '"/Library/Developer/CommandLineTools/usr/bin/python3", ];'),
    # An interpreter is a file, not a directory; and nothing but a truthy value turns the tool on.
    ("instance", PYTHON, "let is_runnable = |p: &Path| (ctx.exists)(p) && !(ctx.is_dir)(p);"),
    ("instance", PYTHON, "if !env_flag_enabled(env_lookup(ENABLE_ENV)) { return Err(ResolveSkipReason::Disabled); }"),
    ("precheck", "llm-router/src/thinking.rs", 'ThinkingSwitch::ChatTemplateKwargs => "chat_template_kwargs",'),
    ("precheck", "llm-router/src/thinking.rs", 'ThinkingSwitch::ReasoningEffort => "reasoning_effort",'),
    ("precheck", "llm-router/src/thinking.rs", 'pub const REASONING_EFFORT_NONE: &str = "none";'),
    ("precheck", "llm-router/src/messages.rs", "text.chars().all(|c| c.is_whitespace() || matches!(c, "
                                               "'\\u{200B}'..='\\u{200D}' | '\\u{2060}' | '\\u{FEFF}'))"),
    ("precheck", "core/src/prompt_assembly/assemble.rs", 'out.push_str("<base>\\n");'),
    ("precheck", NOTEBOOK + "sift/router_sorter.rs", "thinking: ThinkingPolicy::Suppress,"),
    # Which turns may think, and by what they are known.
    ("turns", NOTEBOOK + "thinking.rs", "TurnKind::Plan | TurnKind::Replan | TurnKind::WriteAnswer => ThinkingPolicy::Allow, "
                                        "TurnKind::Routine => routine_effort.map_or(ThinkingPolicy::RouterDefault, "
                                        "ThinkingPolicy::Effort), "
                                        "TurnKind::ForcedAnswer => ThinkingPolicy::Suppress,"),
    # The effort a routine turn may be sent with (issue 1172): its words, and when the daemon refuses it.
    ("precheck", "llm-router/src/thinking.rs", '"low" => Some(ReasoningEffort::Low), "medium" => '
                                               'Some(ReasoningEffort::Medium), "high" => Some(ReasoningEffort::High),'),
    ("precheck", "llm-router/src/thinking.rs", "match raw.trim().to_ascii_lowercase().as_str() { "
                                               '"low" => Some(ReasoningEffort::Low),'),
    ("precheck", NOTEBOOK + "thinking.rs", "let Some(value) = value else { return Ok(None) };"),
    ("precheck", NOTEBOOK + "thinking.rs", "if switch != ThinkingSwitch::ReasoningEffort { return Err("),
    ("precheck", NOTEBOOK + "thinking.rs", "if !thinks_by_default { return Err("),
    ("turns", NOTEBOOK + "thinking.rs", "if forced_answer { TurnKind::ForcedAnswer } else if write_answer { "
                                        "TurnKind::WriteAnswer } else if no_steps_yet { TurnKind::Plan } else if "
                                        "replan_due { TurnKind::Replan } else { TurnKind::Routine }"),
    ("turns", NOTEBOOK + "render.rs", 'fields.push(("notebook",'),
    ("turns", NOTEBOOK + "render.rs", 'vec![("steps", arr(steps))]'),
    ("turns", NOTEBOOK + "render.rs", 'fields.push(("turn_budget",'),
    ("turns", NOTEBOOK + "render.rs", 'fields.push(("last_failure",'),
    ("turns", NOTEBOOK + "render.rs", 'fields.push(("blocks",'),
    ("turns", NOTEBOOK + "render.rs", '&[("directive",'),
    # How a reply is read.
    ("replies", "core/src/scheduler/plan_parser.rs", "serde_json::from_str::<T>(raw)"),
    ("replies", "core/src/scheduler/plan_parser.rs", "raw.find('{')"),
    ("replies", "core/src/scheduler/plan_parser.rs", "from_str(&raw[start..]).into_iter::<T>()"),
    ("replies", NOTEBOOK + "reply/parse.rs", 'if top.contains_key("call") || !top.contains_key("tool") || '
                                       '!top.contains_key("method") {'),
    ("replies", NOTEBOOK + "reply.rs", "[reply.call.is_some(), reply.answer.is_some(), reply.infeasible.is_some()]"),
    ("replies", NOTEBOOK + "reply.rs", "call.returns.trim_start().starts_with(super::sift::SIFT_READS_DECISION.trim_end())"),
    ("replies", NOTEBOOK + "reply.rs", "!call.tool.is_empty() || !call.method.is_empty() || !call.parameters.is_null()"),
    ("replies", NOTEBOOK + "reply/parse.rs", 'a.get("l1_insight"), None | Some(Value::Null)'),
    ("replies", NOTEBOOK + "reply/parse.rs", "if open.last() != Some(&partner) { if open.len() != 1 { return None; }"),
    ("replies", NOTEBOOK + "reply/parse.rs", "parse_json_lenient::<EachKeyOnce>(raw)"),
    ("replies", NOTEBOOK + "reply/parse.rs", 'text[values.byte_offset()..].trim(), "" | "```"'),
    ("replies", NOTEBOOK + "sift/sorter.rs", "(Some(Value::Bool(false)), _) => SortReply::No, "
                                             "(Some(Value::Bool(true)), Some(Value::Object(got))) =>"),
    ("replies", NOTEBOOK + "sift/sorter.rs", "(Some(Value::Bool(true)), None | Some(Value::Null)) =>"),
)

# Where each variable the benchmark sets for the daemon or the CLI is read.
ENV = {
    "KASTELLAN_DATA_DIR": (CLI + "common.rs", "core/src/main/bootstrap.rs"),
    "KASTELLAN_STATE_DIR": ("core/src/audit_mirror.rs",),
    "KASTELLAN_ARTIFACTS_ROOT": ("core/src/workspace.rs",),
    "KASTELLAN_WORKSPACE_ROOT": ("core/src/workspace.rs",),
    "KASTELLAN_PROMPTS_DIR": ("core/src/main.rs",),
    "KASTELLAN_L0_RULES_FILE": ("core/src/main.rs",),
    "KASTELLAN_PLANNER_MODE": ("core/src/main.rs",),
    "KASTELLAN_EGRESS_FORCE_ROUTING": ("core/src/worker_lifecycle/force_route.rs",),
    "KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA": ("core/src/worker_lifecycle/force_route.rs",),
    "KASTELLAN_MAIL_ENDPOINT": ("core/src/workers/mail.rs",),
    "KASTELLAN_MAIL_TOKEN_FILE": ("core/src/workers/mail.rs",),
    "KASTELLAN_WEB_LOCAL_ENDPOINTS": ("net-classify/src/local_endpoint.rs",),
    "KASTELLAN_WEB_SEARCH_ENDPOINT": ("core/src/workers/web_search.rs",),
    "KASTELLAN_WEB_RESEARCH_ENDPOINT": ("core/src/workers/web_research.rs",),
    "KASTELLAN_PYTHON_EXEC_ENABLE": (PYTHON,),
    "KASTELLAN_TIMEZONE": ("core/src/main.rs",),
    "KASTELLAN_LLM_LOCAL_URL": (CONFIG,),
    "KASTELLAN_LLM_LOCAL_MODEL": (CONFIG,),
    "KASTELLAN_LLM_EMBEDDING_URL": (CONFIG,),
    "KASTELLAN_LLM_GUARD_URL": (CONFIG,),
    "KASTELLAN_LLM_DISABLE_THINKING": (CONFIG,),
    "KASTELLAN_LLM_THINKING_SWITCH": ("llm-router/src/thinking.rs",),
    "KASTELLAN_LLM_ROUTINE_EFFORT": (NOTEBOOK + "thinking.rs",),
}

# The daemon's types for a reply: each field's type, "?" before it if the field may be left out.
STATE, TYPES = NOTEBOOK + "state.rs", "core/src/cassandra/types.rs"
STRUCTS = {
    (NOTEBOOK + "reply.rs", "NotebookReply"): {
        "tick": "?Option<TickSpec>", "steps": "?Option<Vec<StepSpec>>", "call": "?Option<CallSpec>",
        "answer": "?Option<AnswerSpec>", "infeasible": "?Option<InfeasibleSpec>"},
    (NOTEBOOK + "reply.rs", "TickSpec"): {
        "step": "u32", "note": "String", "findings": "?Vec<FindingSpec>", "summary": "?String"},
    (NOTEBOOK + "reply.rs", "CallSpec"): {
        "step": "u32", "tool": "?String", "method": "?String", "parameters": "?serde_json::Value", "returns": "String",
        "done_when": "String", "classification": "DataClass", "floor_request": "?Option<DataClass>",
        "invoke_skill": "?Option<InvokeDirective>"},
    (NOTEBOOK + "reply.rs", "AnswerSpec"): {
        "body": "String", "data_ceiling": "?Option<DataClass>", "refused": "?Option<RefusedReason>",
        "table": "?Option<TableSpec>", "l1_insight": "?Option<String>", "l3_skill": "?Option<L3SkillCandidate>",
        "python_skill": "?Option<PythonSkillCandidate>"},
    (NOTEBOOK + "reply.rs", "TableSpec"): {
        "scrapbook": "Refs", "columns": "?Option<Vec<String>>", "order_by": "?Option<super::sift::table::OrderBy>",
        "limit": "?Option<usize>"},
    (NOTEBOOK + "reply.rs", "InfeasibleSpec"): {"reason": "String"},
    (STATE, "StepSpec"): {"id": "u32", "purpose": "String", "tool": "String", "done_when": "String",
                          "status": "?Option<serde_json::Value>", "note": "?Option<serde_json::Value>"},
    (STATE, "FindingSpec"): {"text": "String", "source": "String", "step": "?Option<serde_json::Value>"},
    (NOTEBOOK + "sift/table.rs", "OrderBy"): {"column": "String", "desc": "?bool"},
    (TYPES, "InvokeDirective"): {"name": "String", "args": "?BTreeMap<String, String>", "params": "?serde_json::Value"},
    (TYPES, "RefusedReason"): {"principle": "u8", "reason": "String"},
}


def fields_of(file: str, name: str) -> tuple:
    """(the fields of a struct as in STRUCTS, whether it refuses a field it does not know)."""
    head, body = re.search(r"((?:#\[[^\n]*\]\s*)*)pub(?:\(crate\))? struct {} \{{(.*?)\n\}}".format(name),
                           source(file), re.DOTALL).groups()
    found = {}
    for attributes, field, kind in re.findall(r"((?:#\[[^\]]*\] )*)pub (\w+): (.*?),(?= #\[| pub |$)", squeezed(body)):
        renamed = re.search(r'rename = "(\w+)"', attributes)
        found[renamed.group(1) if renamed else field] = ("?" if "default" in attributes else "") + kind
    return found, "deny_unknown_fields" in head


class MirrorTest(unittest.TestCase):
    def test_every_copied_text_is_still_in_its_source(self):
        for module, file, text in MIRRORS:
            with self.subTest(module=module, file=file, text=text):
                self.assertTrue(text in squeezed(source(file)))

    def test_every_skill_that_must_look_has_a_tool_whose_method_begins_as_score_expects(self):
        """`score._reached` tells the calls of a skill by how a method begins. A skill whose beginning no
        method has could never have a question without an answer scored right."""
        methods = re.findall(r'"(\w+\.\w+)"', " ".join(text for module, _, text in MIRRORS if module == "score"))
        self.assertGreater(len(methods), 6)
        beginnings = {prefix for prefixes in score.LOOKS.values() for prefix in prefixes}
        for prefix in beginnings:
            self.assertTrue([m for m in methods if m.startswith(prefix)], prefix)
        self.assertEqual({m.split(".")[0] + "." for m in methods}, beginnings)
        # The tools a skill must have had alive are told by the same beginnings.
        self.assertEqual({prefix for prefixes in score.TOOLS.values() for prefix in prefixes}, beginnings)
        self.assertLessEqual(set(score.TOOLS), set(runner.SKILLS))
        # Every skill with such a tool is one a run can ask about; "knowledge" has no tool to look with.
        self.assertLessEqual(set(score.LOOKS), set(runner.SKILLS))
        self.assertNotIn("knowledge", score.LOOKS)

    def test_every_module_with_a_copy_names_its_source_in_its_docstring(self):
        rows = {(module, file) for module, file, _ in MIRRORS}
        rows |= {("instance", file) for name, files in ENV.items() if "_LLM_" not in name for file in files}
        for module, file in sorted(rows):
            with self.subTest(module=module, file=file):
                self.assertIn(file.rsplit("/", 1)[1], importlib.import_module("kbench." + module).__doc__)

    def test_every_variable_is_read_where_the_table_says(self):
        for name, files in ENV.items():
            for file in files:
                with self.subTest(name=name, file=file):
                    self.assertIn('"{}"'.format(name), source(file))

    def test_the_table_has_every_variable_kbench_knows(self):
        used = set()
        for path in Path(lifecycle.__file__).parent.glob("*.py"):
            used.update(re.findall(r'"(KASTELLAN_[A-Z0-9_]+[A-Z0-9])"', path.read_text(encoding="utf-8")))
        self.assertGreater(len(used), 10)
        self.assertEqual(used - set(ENV), set())

    def test_the_named_copies_are_the_same_as_the_sources(self):
        self.assertEqual(audit.CODE_AUTHOR, rust("CODE_AUTHOR", "core/src/scheduler/notebook/partial.rs"))
        self.assertEqual(live.UNIT, rust("CORE_SERVICE_NAME", "supervisor/src/specs.rs") + ".service")
        self.assertEqual(live._PROGRAM, ".local/lib/kastellan/kastellan")
        stop_s = int(re.search(r"const DEFAULT_TIMEOUT_STOP_SEC: u32 = (\d+);",
                               source("supervisor/src/systemd_user/builder.rs")).group(1))
        self.assertGreater(live._UNIT_TIMEOUT_S, 2 * stop_s)
        self.assertLess(live._TIMEOUT_S, live._UNIT_TIMEOUT_S)
        self.assertEqual(asking._CANCELLED, "cancelled")
        self.assertIn(realism._FLOOR_HELD, squeezed(source(CLI + "ask.rs")))
        lists = re.findall(r"pub const PYTHON_CANDIDATES: &\[&str\] = &\[(.*?)\];", source(PYTHON), re.DOTALL)
        self.assertEqual([tuple(re.findall(r'"([^"]+)"', found)) for found in lists],
                         [instance._PYTHON["linux"], instance._PYTHON["darwin"]])
        self.assertIn("python-exec", lifecycle._TOOLS)
        self.assertIn(rust("DEFAULT_BIN_NAME", PYTHON), instance._REQUIRED_BINARIES)
        self.assertEqual(set(audit._INSIGHT_ENDINGS), {
            rust(name, "core/src/scheduler/audit/memory_rows.rs")
            for name in ("ACTION_L1_PROMOTED", "ACTION_L1_INJECTION_BLOCKED")})
        self.assertEqual(replies._SIFT_READS, rust("SIFT_READS_DECISION", NOTEBOOK + "sift/mod.rs").rstrip())
        self.assertEqual(precheck._BASE, "<base>\n")
        self.assertEqual(set(precheck._DIALECTS), {"chat_template_kwargs", "reasoning_effort"})
        classes = re.search(r"pub enum DataClass \{(.*?)\}", source(TYPES), re.DOTALL).group(1)
        self.assertEqual(replies._CLASSES, tuple(re.findall(r"\w+", classes)))
        fields = re.search(r"const CALL_FIELDS: .*? = \[(.*?)\];", source(NOTEBOOK + "reply/parse.rs"), re.DOTALL).group(1)
        self.assertEqual(replies._CALL_KEYS, tuple(re.findall(r'"(\w+)"', fields)))

    def test_each_directive_begins_as_the_turns_are_told_apart_by(self):
        for name, file, kind in (("WRITE_ANSWER_DIRECTIVE", "thinking.rs", turns.WRITE_ANSWER),
                                 ("ANSWER_DIRECTIVE", "run.rs", turns.FORCED_ANSWER)):
            text = rust(name, NOTEBOOK + file)
            self.assertEqual([found for head, found in turns._DIRECTIVES.items() if text.startswith(head)], [kind])

    def test_what_counts_as_blank_is_what_rust_calls_white_space_and_the_five_without_width(self):
        # The Unicode property White_Space, which `char::is_whitespace` is.
        white = "\t\n\x0b\x0c\r \x85\xa0\u1680\u2028\u2029\u202f\u205f\u3000" + "".join(map(chr, range(0x2000, 0x200b)))
        self.assertEqual(set(precheck._BLANK), set(white) | set("\u200b\u200c\u200d\u2060\ufeff"))
        self.assertLessEqual(set(string.whitespace), set(white))

    def test_the_types_of_a_reply_have_the_fields_that_are_checked(self):
        for (file, name), wanted in STRUCTS.items():
            with self.subTest(name=name):
                found, strict = fields_of(file, name)
                self.assertEqual(found, wanted)
                self.assertEqual(strict, name != "RefusedReason")

    def test_the_daemon_ends_a_task_in_the_order_the_clean_up_relies_on(self):
        """`task.finalize`, then what the insight became, then the task's directory; one task at a time."""
        text = squeezed(source("core/src/scheduler/runner.rs"))
        places = [text.index(part) for part in (
            "ACTION_TASK_RUNNING, claimed.id, claimed.lane", "let Some(final_state) = result.outcome.final_state() else",
            "write_finalize_row(pool, &claimed,", "write_l1_promoted_row(pool,",
            "if let Some(dir) = task_out_dir { let _ = std::fs::remove_dir(&dir); }")]
        self.assertEqual(places, sorted(places))

    def test_ask_ends_with_0_when_its_task_waits_and_with_1_when_it_lost_it(self):
        text = squeezed(source(CLI + "ask.rs"))
        waits = text[text.index('Some("task.awaiting_operator") =>'):text.index('Some("task.finished") =>')]
        self.assertEqual(re.findall(r"ExitCode::from\((\d+)\)", waits), ["0"])
        lost = text[text.index("if failures > FOLLOW_RETRIES {"):]
        self.assertEqual(re.search(r"ExitCode::from\((\d+)\)", lost).group(1), "1")


class PageFormTest(unittest.TestCase):
    """The web workers' extractor is tested on pages in the generator's form; these are those pages."""
    EXTRACT = "workers/web-common/src/extract.rs"

    def constant(self, name):
        """A Rust string constant as the text it stands for."""
        return rust(name, self.EXTRACT).replace("\\n", "\n").replace('\\"', '"')

    def test_the_extractors_sample_page_is_what_the_generator_writes(self):
        self.assertEqual(self.constant("KBENCH_PAGE"), web.html_page("Sample title", [
            "First paragraph with AUD 1,284.37.", "Second paragraph, opened on 14 December 2019.",
            "Third: permit HB-2291-K."]))

    def test_the_extractors_smallest_page_is_smaller_than_any_the_generator_writes(self):
        small = web.html_page("A small page", [
            "One short paragraph of a small page.", "A second, as short as the first.", "And a third to end it."])
        self.assertEqual(self.constant("KBENCH_SMALLEST_PAGE"), small)
        # `test_webfiller` demands three paragraphs and 200 characters of text of every page.
        self.assertEqual(small.count("<p>"), 3)
        self.assertLess(len(small) - len(web.html_page("", [])), 200)


if __name__ == "__main__":
    unittest.main()
