"""The instance's pure parts. Nothing here starts or signals a process."""
from __future__ import annotations

import hashlib
import json
import os
import re
import stat
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess, TimeoutExpired

from kbench import lifecycle, procs, webserver
from kbench.instance import (
    _LIVE, IsolationError, MailEndpoint, SettingsError, WebEndpoint, assert_isolated, cli_env, copy_binaries,
    daemon_env, paths, pg_bin_dir, python_interpreter, read_settings, runs_dir, web_endpoint, web_port,
)

REQUIRED = ("kastellan", "kastellan-cli", "kastellan-db-init", "kastellan-worker-mail",
            "kastellan-worker-egress-proxy", "kastellan-worker-web-fetch", "kastellan-worker-web-search",
            "kastellan-worker-web-research", "kastellan-worker-python-exec")
WEB_KEYS = ("KASTELLAN_WEB_LOCAL_ENDPOINTS", "KASTELLAN_WEB_SEARCH_ENDPOINT", "KASTELLAN_WEB_RESEARCH_ENDPOINT")


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.h = self.tmp / "home"
        self.h.mkdir()
        self.env = {"HOME": str(self.h)}
        self.p = paths({"HOME": str(self.h), "KBENCH_HOME": str(self.tmp / "bench")})
        self.base = {"HOME": str(self.h), "USER": "u", "PATH": "/bin",
                     "XDG_RUNTIME_DIR": "/run/user/1", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/b"}


class PathsTest(Case):
    def test_layout_under_the_default_home_and_nothing_created(self):
        p = paths(self.env)
        home = self.h / ".local" / "share" / "kastellan-bench"
        self.assertEqual(p.home, home)
        self.assertEqual(p.pg_data, home / "pg" / "data")
        self.assertEqual(p.pg_sockets, home / "pg" / "data" / "sockets")
        for name in ("bin", "state", "artifacts", "prompts", "seeds", "logs", "run", "worlds", "lm",
                     "fastembed", "workspace"):
            self.assertEqual(getattr(p, name), home / name)
        self.assertEqual(os.listdir(str(self.h)), [])

    def test_kbench_home_wins_and_a_relative_one_is_made_absolute(self):
        self.assertEqual(paths({"KBENCH_HOME": "/x/y"}).home, Path("/x/y"))
        self.assertTrue(paths({"KBENCH_HOME": "rel"}).state.is_absolute())

    def test_without_kbench_home_the_layout_needs_an_absolute_home(self):
        for env in ({}, {"HOME": ""}, {"HOME": "rel"}, {"KBENCH_HOME": "", "HOME": "rel"}):
            with self.assertRaisesRegex(IsolationError, "HOME is not set to an absolute path"):
                paths(env)

    def test_runs_dir(self):
        self.assertEqual(runs_dir(self.env), self.h / ".local/state/kastellan/bench")
        self.assertEqual(runs_dir(dict(self.env, KBENCH_RUNS="/r")), Path("/r"))

    def test_runs_dir_refuses_any_other_place_in_a_live_directory(self):
        for bad in (".config/kastellan", ".local/state/kastellan", ".local/share/kastellan/x",
                    ".local/state/kastellan/bench/.."):
            with self.assertRaises(IsolationError):
                runs_dir(dict(self.env, KBENCH_RUNS=str(self.h / bad)))


class IsolationTest(Case):
    def refused(self, home):
        env = dict(self.env, KBENCH_HOME=str(home))
        with self.assertRaises(IsolationError, msg=str(home)):
            assert_isolated(paths(env), env)

    def test_home_inside_a_live_directory_is_refused(self):
        for bad in [".local/share/kastellan", ".local/share/kastellan/bench", ".config/kastellan",
                    ".config/localmail/x", ".local/state/kastellan", ".local/state/kastellan/bench",
                    ".kastellan", ".kastellan/artifacts", ".local/lib/kastellan"]:
            self.refused(self.h / bad)

    def test_home_containing_a_live_directory_is_refused(self):
        for bad in [self.h, self.h / ".config", self.h / ".local/share", self.tmp, Path("/")]:
            self.refused(bad)

    def test_a_symlink_or_dot_dot_does_not_slip_past(self):
        live = self.h / ".config" / "kastellan"
        live.mkdir(parents=True)
        (self.tmp / "link").symlink_to(live)
        self.refused(self.tmp / "link")
        self.refused(self.tmp / "link" / "bench")
        self.refused(self.h / "a" / ".." / ".config" / "kastellan")

    def test_a_difference_of_case_only_does_not_slip_past(self):
        self.refused(self.h / ".Config" / "Kastellan")

    def test_a_sub_directory_linked_into_a_live_directory_is_refused(self):
        live = self.h / ".local" / "state" / "kastellan"
        live.mkdir(parents=True)
        (self.tmp / "bench").mkdir()
        (self.tmp / "bench" / "state").symlink_to(live)
        self.refused(self.tmp / "bench")

    def test_every_directory_the_daemon_calls_its_own_is_a_live_one(self):
        source = (lifecycle.REPO / "core/src/workers/interpreter_deps/root.rs").read_text(encoding="utf-8")
        listed = re.search(r"let sensitive: \[PathBuf; (\d+)\] = \[(.*?)\];", source, re.DOTALL)
        found = ["/".join(re.findall(r'\.join\("([^"]+)"\)', line)) for line in listed[2].strip().splitlines()]
        self.assertEqual(len(found), int(listed[1]))
        self.assertIn(".config/kastellan", found)
        # The one without a part is HOME itself, which cannot be a benchmark home as it holds the others.
        self.assertEqual(set(found) - {""} - set(_LIVE), set())

    def test_no_home_variable_is_refused(self):
        with self.assertRaises(IsolationError):
            assert_isolated(self.p, {})

    def test_a_home_of_its_own_that_does_not_exist_yet_is_fine(self):
        assert_isolated(self.p, self.env)
        assert_isolated(paths(self.env), self.env)


class PrivateTest(Case):
    def mode(self, path):
        return stat.S_IMODE(path.stat().st_mode)

    def test_the_home_and_run_are_made_for_their_owner_only(self):
        procs.private_home(self.p)
        self.assertEqual((self.mode(self.p.home), self.mode(self.p.run)), (0o700, 0o700))

    def test_an_existing_run_is_tightened(self):
        self.p.run.mkdir(parents=True)
        self.p.run.chmod(0o775)
        procs.private_home(self.p)
        self.assertEqual(self.mode(self.p.run), 0o700)


class SettingsTest(Case):
    def write(self, text):
        path = self.tmp / "settings"
        path.write_bytes(text.encode("utf-8"))
        return path

    def test_refuse_an_instance_key_by_name(self):
        for key in ["KASTELLAN_DATA_DIR", "KASTELLAN_STATE_DIR", "KASTELLAN_MAIL_ENDPOINT",
                    "KASTELLAN_MATRIX_HOMESERVER", "PATH", "KASTELLAN_PLANNER_MODEX", "KASTELLAN_LLM_",
                    " KASTELLAN_LLM_X", "KASTELLAN_LLM_X ", "export KASTELLAN_LLM_X", "kastellan_llm_x"]:
            with self.assertRaisesRegex(SettingsError, key):
                read_settings(self.write(key + "=/x\n"))

    def test_values_are_verbatim(self):
        s = read_settings(self.write(
            '# c\n\nKASTELLAN_LLM_X={"a": "b=c"}\nKASTELLAN_PLANNER_MODE=notebook\n'))
        self.assertEqual(s, {"KASTELLAN_LLM_X": '{"a": "b=c"}', "KASTELLAN_PLANNER_MODE": "notebook"})

    def test_only_the_line_terminator_is_removed(self):
        s = read_settings(self.write('KASTELLAN_LLM_A= "q" \t\r\nKASTELLAN_LLM_B=a\x0cb\u2028c  '))
        self.assertEqual(s, {"KASTELLAN_LLM_A": ' "q" \t', "KASTELLAN_LLM_B": "a\x0cb\u2028c  "})

    def test_a_line_without_equals_names_its_number_and_not_its_text(self):
        with self.assertRaisesRegex(SettingsError, "line 3") as caught:
            read_settings(self.write("# c\n\nsk-something\n"))
        self.assertNotIn("sk-something", str(caught.exception))

    def test_a_duplicate_key_is_refused(self):
        with self.assertRaisesRegex(SettingsError, "KASTELLAN_LLM_X"):
            read_settings(self.write("KASTELLAN_LLM_X=1\nKASTELLAN_LLM_X=2\n"))

    def test_a_nul_in_a_value_names_its_line(self):
        with self.assertRaisesRegex(SettingsError, "line 2.*NUL"):
            read_settings(self.write("# c\nKASTELLAN_LLM_X=a\0b\n"))

    def test_an_unreadable_file_is_a_settings_error(self):
        with self.assertRaises(SettingsError):
            read_settings(self.tmp / "absent")
        (self.tmp / "settings").write_bytes(b"\xff\xfe")
        with self.assertRaises(SettingsError):
            read_settings(self.tmp / "settings")


class EnvTest(Case):
    def test_daemon_env_is_built_from_nothing_else(self):
        base = dict(self.base, KASTELLAN_DATA_DIR="/live", SECRET="x")
        env = daemon_env(self.p, {"KASTELLAN_LLM_LOCAL_MODEL": "m1"}, None, base, model="m2")
        p = self.p
        self.assertEqual(env, dict(
            self.base,
            KASTELLAN_DATA_DIR=str(p.pg_data), KASTELLAN_STATE_DIR=str(p.state),
            KASTELLAN_ARTIFACTS_ROOT=str(p.artifacts), KASTELLAN_WORKSPACE_ROOT=str(p.workspace),
            KASTELLAN_PROMPTS_DIR=str(p.prompts),
            KASTELLAN_L0_RULES_FILE=str(p.seeds / "memory" / "l0_meta_rules.toml"),
            KASTELLAN_EGRESS_FORCE_ROUTING="1", KASTELLAN_PYTHON_EXEC_ENABLE="1", KASTELLAN_TIMEZONE="UTC",
            KASTELLAN_LLM_LOCAL_MODEL="m2"))

    def test_the_daemons_clock_is_in_utc_on_every_host(self):
        """The daemon tells the planner the time in its own zone, which is the host's unless it is given
        one. A question about "my" date must not have one answer in Sydney and another in Denver."""
        for base in (self.base, dict(self.base, TZ="Australia/Sydney", KASTELLAN_TIMEZONE="America/Denver")):
            env = daemon_env(self.p, {}, None, base, None)
            self.assertEqual(env["KASTELLAN_TIMEZONE"], "UTC")
            self.assertNotIn("TZ", env)
        path = self.tmp / "settings.env"
        path.write_text("KASTELLAN_TIMEZONE=Australia/Sydney\n")
        with self.assertRaisesRegex(SettingsError, "KASTELLAN_TIMEZONE"):
            read_settings(path)
        with self.assertRaisesRegex(SettingsError, "KASTELLAN_TIMEZONE"):
            daemon_env(self.p, {"KASTELLAN_TIMEZONE": "Australia/Sydney"}, None, self.base, None)

    def test_python_is_on_whatever_else_the_daemon_is_given(self):
        mail = MailEndpoint("https://127.0.0.1:1", self.tmp / "token", self.tmp / "ca")
        for env in (daemon_env(self.p, {}, None, self.base, None),
                    daemon_env(self.p, {"KASTELLAN_LLM_X": "y"}, mail, self.base, "m", web_endpoint(18712))):
            self.assertEqual({key: value for key, value in env.items() if "PYTHON" in key},
                             {"KASTELLAN_PYTHON_EXEC_ENABLE": "1"})

    def test_the_settings_cannot_turn_python_off_or_choose_how_it_runs(self):
        """Else two runs of one world would differ in the tools the model was offered."""
        for key in ("KASTELLAN_PYTHON_EXEC_ENABLE", "KASTELLAN_PYTHON_EXEC_PYTHON",
                    "KASTELLAN_PYTHON_EXEC_USE_MICROVM", "KASTELLAN_PYTHON_EXEC_USE_CONTAINER"):
            path = self.tmp / "settings.env"
            path.write_text(key + "=0\n")
            with self.assertRaisesRegex(SettingsError, key):
                read_settings(path)
            with self.assertRaisesRegex(SettingsError, key):
                daemon_env(self.p, {key: "0"}, None, self.base, None)

    def test_absent_pass_through_variables_stay_absent_and_no_model_keeps_the_setting(self):
        env = daemon_env(self.p, {"KASTELLAN_LLM_LOCAL_MODEL": "m1"}, None, {"HOME": "/h"}, None)
        self.assertEqual(env["KASTELLAN_LLM_LOCAL_MODEL"], "m1")
        for name in ("USER", "PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"):
            self.assertNotIn(name, env)

    def test_settings_handed_in_cannot_override_the_instance(self):
        with self.assertRaisesRegex(SettingsError, "KASTELLAN_DATA_DIR"):
            daemon_env(self.p, {"KASTELLAN_DATA_DIR": "/live"}, None, self.base, None)

    def test_mail_endpoint_adds_three_keys_and_valid_json(self):
        mail = MailEndpoint("https://127.0.0.1:18743", self.p.lm / "t", self.p.lm / "c.pem")
        env = daemon_env(self.p, {}, mail, self.base, None)
        without = daemon_env(self.p, {}, None, self.base, None)
        self.assertEqual(set(env) - set(without), {
            "KASTELLAN_MAIL_ENDPOINT", "KASTELLAN_MAIL_TOKEN_FILE", "KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA"})
        self.assertEqual(env["KASTELLAN_MAIL_ENDPOINT"], "https://127.0.0.1:18743")
        self.assertEqual(env["KASTELLAN_MAIL_TOKEN_FILE"], str(self.p.lm / "t"))
        self.assertEqual(env["KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA"],
                         '{"127.0.0.1":"%s"}' % (self.p.lm / "c.pem"))

    def test_the_web_endpoint_adds_three_keys_with_exactly_these_values(self):
        web = web_endpoint(18712)
        self.assertEqual(web, WebEndpoint("[::1]:18712", "http://[::1]:18712"))
        env = daemon_env(self.p, {}, None, self.base, None, web)
        without = daemon_env(self.p, {}, None, self.base, None)
        self.assertEqual({key: env[key] for key in set(env) - set(without)}, {
            # A JSON list, quotes and all: the daemon parses the value.
            "KASTELLAN_WEB_LOCAL_ENDPOINTS": '["[::1]:18712"]',
            "KASTELLAN_WEB_SEARCH_ENDPOINT": "http://[::1]:18712/search",
            "KASTELLAN_WEB_RESEARCH_ENDPOINT": "http://[::1]:18712/search"})
        self.assertEqual(sorted(set(env) - set(without)), sorted(WEB_KEYS))
        # No address for embeddings: `web.research` then ranks what it read by words alone.
        self.assertNotIn("KASTELLAN_WEB_RESEARCH_EMBED_ENDPOINT", env)

    def test_without_a_web_endpoint_no_web_key_is_set(self):
        mail = MailEndpoint("https://127.0.0.1:18743", self.p.lm / "t", self.p.lm / "c.pem")
        for env in (daemon_env(self.p, {}, None, self.base, None), daemon_env(self.p, {}, mail, self.base, "m")):
            self.assertEqual([key for key in env if "_WEB_" in key], [])

    def test_the_web_endpoint_is_where_the_server_listens_and_searches(self):
        for port in (18712, 4711):
            web = web_endpoint(port)
            self.assertEqual(web.base, webserver.base_url(port))
            self.assertEqual(web.address, "[{}]:{}".format(webserver.HOST, port))
            env = daemon_env(self.p, {}, None, self.base, None, web)
            self.assertEqual(env["KASTELLAN_WEB_SEARCH_ENDPOINT"], web.base + webserver.SEARCH_PATH)

    def test_the_settings_cannot_name_a_web_endpoint(self):
        """Else a settings file could point the benchmark's web tools at the real web."""
        for key in WEB_KEYS + ("KASTELLAN_WEB_FETCH_ALLOWLIST", "KASTELLAN_WEB_RESEARCH_EMBED_ENDPOINT"):
            path = self.tmp / "settings.env"
            path.write_text(key + "=x\n")
            with self.assertRaisesRegex(SettingsError, key):
                read_settings(path)
            with self.assertRaisesRegex(SettingsError, key):
                daemon_env(self.p, {key: "x"}, None, self.base, None, web_endpoint(18712))

    def test_the_web_port_is_18712_unless_the_environment_names_another(self):
        self.assertEqual(webserver.DEFAULT_PORT, 18712)
        for env, port in (({}, 18712), ({"KBENCH_WEB_PORT": ""}, 18712), ({"KBENCH_WEB_PORT": "1024"}, 1024),
                          ({"KBENCH_WEB_PORT": "65535"}, 65535)):
            self.assertEqual(web_port(env), port, env)
        for bad in ("x", "80", "1023", "65536", "187120", "18712 ", "-18712", "1e4"):
            with self.assertRaisesRegex(SettingsError, "KBENCH_WEB_PORT is {!r}, not a port from 1024 to 65535"
                                        .format(bad).replace("(", "[(]")):
                web_port({"KBENCH_WEB_PORT": bad})

    def test_a_newline_or_nul_in_any_value_is_refused(self):
        for bad in ("a\nb", "a\0b"):
            with self.assertRaisesRegex(SettingsError, "KASTELLAN_LLM_X"):
                daemon_env(self.p, {"KASTELLAN_LLM_X": bad}, None, self.base, None)
            with self.assertRaisesRegex(SettingsError, "KASTELLAN_LLM_LOCAL_MODEL"):
                daemon_env(self.p, {}, None, self.base, bad)
            with self.assertRaisesRegex(SettingsError, "USER"):
                daemon_env(self.p, {}, None, dict(self.base, USER=bad), None)

    def test_cli_env_always_names_the_bench_cluster(self):
        for base in (dict(self.base, KASTELLAN_DATA_DIR="/live", SECRET="x"), {}):
            want = {k: v for k, v in base.items() if k in self.base}
            want["KASTELLAN_DATA_DIR"] = str(self.p.pg_data)
            self.assertEqual(cli_env(self.p, base), want)


class PgBinTest(Case):
    def runner(self, stdout=None, code=0):
        def run(argv, **kwargs):
            self.assertEqual(argv, ["pg_config", "--bindir"])
            if stdout is None:
                raise FileNotFoundError("pg_config")
            return CompletedProcess(argv, code, stdout, "")
        return run

    def make(self, version, with_pg_ctl=True):
        d = self.tmp / "pg" / version / "bin"
        d.mkdir(parents=True)
        if with_pg_ctl:
            (d / "pg_ctl").write_text("")
        return d

    def test_the_variable_wins(self):
        self.assertEqual(pg_bin_dir({"KBENCH_PG_BIN": "/v"}, run=self.runner("/c\n")), Path("/v"))

    def test_then_pg_config(self):
        self.assertEqual(pg_bin_dir({}, run=self.runner("/c\n")), Path("/c"))

    def test_then_the_newest_known_directory_with_pg_ctl(self):
        self.make("9")
        newest = self.make("16")
        self.make("17", with_pg_ctl=False)
        patterns = (str(self.tmp / "pg" / "*" / "bin"),)
        for run in (self.runner(None), self.runner("", 1), self.runner("")):
            self.assertEqual(pg_bin_dir({}, run=run, patterns=patterns), newest)

    def test_a_pg_config_that_hangs_is_passed_over(self):
        def run(argv, **kwargs):
            raise TimeoutExpired(argv, kwargs["timeout"])

        found = self.make("16")
        self.assertEqual(pg_bin_dir({}, run=run, patterns=(str(self.tmp / "pg" / "*" / "bin"),)), found)

    def test_else_a_clear_error(self):
        with self.assertRaisesRegex(FileNotFoundError, "KBENCH_PG_BIN"):
            pg_bin_dir({}, run=self.runner(None), patterns=(str(self.tmp / "no" / "*"),))


class CopyTest(Case):
    def build(self, names=REQUIRED):
        src = self.tmp / "release"
        src.mkdir()
        for name in names:
            (src / name).write_text("bytes of " + name)
            (src / name).chmod(0o700)
        return src

    def test_copies_only_the_binaries_and_reports_digests(self):
        src = self.build(REQUIRED + ("kastellan-extra",))
        (src / "kastellan.d").write_text("x")
        (src / "kastellan.d").chmod(0o700)
        (src / "kastellan-notexec").write_text("x")
        (src / "other").write_text("x")
        (src / "other").chmod(0o700)
        (src / "kastellan-dir").mkdir()
        dst = self.tmp / "bin"
        dst.mkdir()
        (dst / "kastellan").write_text("old")
        old_inode = (dst / "kastellan").stat().st_ino
        got = copy_binaries(src, dst)
        want = sorted(REQUIRED + ("kastellan-extra",))
        self.assertEqual(sorted(got), want)
        self.assertEqual(sorted(os.listdir(str(dst))), want)
        for name in want:
            self.assertEqual((dst / name).read_text(), "bytes of " + name)
            self.assertEqual(stat.S_IMODE((dst / name).stat().st_mode), 0o755)
            self.assertEqual(got[name], hashlib.sha256((dst / name).read_bytes()).hexdigest())
        # Renamed into place, not written over: a running binary keeps its file.
        self.assertNotEqual((dst / "kastellan").stat().st_ino, old_inode)

    def test_a_build_without_the_python_worker_is_refused_by_its_name(self):
        src = self.build(tuple(name for name in REQUIRED if name != "kastellan-worker-python-exec"))
        with self.assertRaisesRegex(FileNotFoundError, "lacks kastellan-worker-python-exec; build with"):
            copy_binaries(src, self.tmp / "bin")

    def test_names_what_is_missing(self):
        src = self.build(("kastellan", "kastellan-cli", "kastellan-db-init"))
        with self.assertRaisesRegex(FileNotFoundError,
                                    "kastellan-worker-mail, kastellan-worker-egress-proxy"):
            copy_binaries(src, self.tmp / "bin")
        self.assertFalse((self.tmp / "bin").exists())



class InterpreterTest(unittest.TestCase):
    """`python_interpreter`: the interpreter the daemon will take, by the daemon's own order."""

    def test_it_is_the_first_candidate_that_is_a_file(self):
        linux = ("/usr/bin/python3", "/usr/local/bin/python3")
        mac = ("/opt/homebrew/bin/python3", "/usr/local/bin/python3",
               "/Library/Developer/CommandLineTools/usr/bin/python3")
        for platform, candidates in (("linux", linux), ("darwin", mac)):
            for have in ([], candidates[:1], candidates[1:], candidates[-1:], list(candidates)):
                found = python_interpreter(exists=lambda path: path in have, platform=platform)
                self.assertEqual(found, have[0] if have else None, (platform, have))

    def test_on_a_mac_the_python_in_usr_bin_is_not_taken(self):
        """It is a shim that cannot run inside the sandbox, and the daemon leaves it out."""
        self.assertIsNone(python_interpreter(exists=lambda path: path == "/usr/bin/python3", platform="darwin"))

    def test_by_default_it_looks_at_this_host(self):
        found = python_interpreter()
        self.assertTrue(found is None or os.path.isfile(found))


if __name__ == "__main__":
    unittest.main()
