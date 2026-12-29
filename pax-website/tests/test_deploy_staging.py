import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from email.message import Message
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import deploy_website as deploy
import publish_runtime as delivery
from prepare_production import assemble


class WebsiteLauncher(unittest.TestCase):
    # The copied launcher runs a reporting stub instead of the AWS publisher.

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="website launcher ")
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name).resolve()
        self.root = self.base / "linked checkout" / "pax"
        self.website = self.root / "pax-website"
        (self.website / "tools").mkdir(parents=True)
        for name in ("deploy.staging.sh", "deploy.prod.sh", "tools/deploy.sh"):
            path = self.website / name
            path.write_bytes((deploy.WEBSITE / name).read_bytes())
            path.chmod(0o755)
        (self.website / "tools/deploy_website.py").write_text(
            'import json, os, sys\n'
            'env = {"production": "WEBSITE", "staging": "STAGING"}[sys.argv[1]]\n'
            'print(json.dumps([sys.argv[2:], os.getenv("PAX_CLI"), '
            'os.getenv(f"PAX_{env}_CLOUDFRONT_DISTRIBUTION_ID"), os.getcwd(), sys.argv[1]]))\n'
        )
        self.bin = self.base / "bin"
        self.bin.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("PAX_")}
        self.env["PATH"] = str(self.bin) + os.pathsep + self.env["PATH"]
        for name in ("cargo", "git", "aws", "terraform", "pax-cli"):
            self.executable(self.bin / name, "exit 99")

    def executable(self, path, body):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("#!/bin/bash\nset -eu\n" + body + "\n")
        path.chmod(0o755)

    def launch(self, *args, success=True, script="deploy.staging.sh"):
        result = subprocess.run([self.website / script, *args], env=self.env, cwd=self.base, capture_output=True, text=True)
        if not success:
            self.assertNotEqual(result.returncode, 0)
            return result.stderr
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout)

    def test_offline_modes_skip_deployment_tools(self):
        for args in ([], ["--dry-run"], ["--help"], ["--publish", "--help"]):
            self.assertEqual(self.launch(*args), [args, None, None, str(self.base), "staging"])
            self.assertEqual(self.launch(*args, script="deploy.prod.sh"),
                             [args, None, None, str(self.base), "production"])

    def test_linked_worktree_uses_local_cli_and_main_checkout_sibling(self):
        self.env["MAIN"] = str(self.base / "primary" / "pax")
        self.env["WORKTREE"] = str(self.root)
        self.executable(self.bin / "git", '''test "$2" = "$WORKTREE"
echo "$MAIN/.git"''')
        self.executable(self.bin / "cargo", '''test "$PWD" = "$WORKTREE"
mkdir -p target/debug
cp "$WORKTREE/verifier" target/debug/pax-cli''')
        self.executable(self.root / "verifier", 'test "$*" = "web verify --help"\necho --require-br')
        self.executable(self.base / "primary/pax-infra/with-site", '''test "$1" = staging
shift
export PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID=staging
exec "$@"''')
        args = ["--web-dir", "other build", "--publish"]
        self.assertEqual(self.launch(*args), [
            args, str(self.root / "target/debug/pax-cli"), "staging", str(self.base), "staging"])

    def test_production_ignores_staging_settings_and_selects_production_helper(self):
        infra = self.base / "custom infra"
        self.env.update(PAX_CLI="pax-cli", PAX_INFRA_DIR=str(infra),
                        PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID="wrong-site")
        self.executable(self.bin / "pax-cli", "echo --require-br")
        self.assertIn("PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID",
                      self.launch("--publish", script="deploy.prod.sh", success=False))
        self.executable(infra / "with-site", 'test "$1" = production\nshift\n'
                        'export PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID=from-infra\nexec "$@"')
        self.assertEqual(self.launch("--publish", script="deploy.prod.sh"),
                         [["--publish"], "pax-cli", "from-infra", str(self.base), "production"])
        self.env["PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID"] = "explicit"
        self.assertEqual(self.launch("--publish", script="deploy.prod.sh")[2], "explicit")

    def test_explicit_settings_and_incompatible_cli(self):
        cli = self.base / "custom cli"
        self.env.update(PAX_CLI=str(cli), PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID="explicit")
        self.executable(cli, "echo --require-br")
        self.assertEqual(self.launch("--publish")[1:3], [str(cli), "explicit"])
        self.executable(cli, "echo 'old cli'")
        self.assertIn("web verify --require-br", self.launch("--publish", success=False))

    def test_infra_override_and_missing_helper(self):
        infra = self.base / "custom infra"
        self.env.update(PAX_CLI="pax-cli", PAX_INFRA_DIR=str(infra))
        self.assertIn("PAX_INFRA_DIR", self.launch("--publish", success=False))
        self.executable(self.bin / "pax-cli", "echo --require-br")
        self.executable(infra / "with-site",
                        'shift\nexport PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID=custom\nexec "$@"')
        self.assertEqual(self.launch("--publish")[2], "custom")

    def test_bindgen_matches_the_website_even_with_a_stale_global_install(self):
        self.executable(self.bin / "cargo", 'test "$1" = tree\necho "wasm-bindgen v0.2.130"')
        self.executable(self.bin / "wasm-bindgen", 'echo "wasm-bindgen 0.2.126"')
        cached = self.base / "Library/Caches/.wasm-pack/wasm-bindgen-cargo-install-0.2.130/wasm-bindgen"
        with patch.dict(os.environ, PATH=self.env["PATH"], HOME=str(self.base)):
            self.executable(cached, 'echo "wasm-bindgen 0.2.125"')
            with self.assertRaisesRegex(ValueError, "wasm-bindgen-cli 0.2.130"):
                deploy.matching_bindgen()
            self.executable(cached, 'echo "wasm-bindgen 0.2.130"')
            self.assertEqual(deploy.matching_bindgen(), str(cached))
            self.executable(self.bin / "wasm-bindgen", 'echo "wasm-bindgen 0.2.130"')
            self.assertEqual(deploy.matching_bindgen(), str(self.bin / "wasm-bindgen"))


class WebsiteBuild(unittest.TestCase):
    def test_publish_builds_before_packaging_with_the_selected_tools(self):
        steps = Mock()
        steps.prepare.return_value = ("/test/", [], [])
        with patch.object(sys, "argv", ["deploy", "--publish"]), \
                patch.dict(os.environ, PAX_CLI="custom cli", PAX_WASM_BINDGEN="custom bindgen"), \
                patch.object(deploy, "matching_bindgen") as discover, \
                patch.object(subprocess, "run", steps.build), \
                patch.object(deploy, "prepare", steps.prepare), \
                patch.object(deploy, "publish", steps.publish), patch.object(deploy, "verify_blog") as check:
            deploy.main(deploy.PRODUCTION)
        check.assert_called_once_with(deploy.PRODUCTION)
        self.assertEqual(steps.publish.call_args.args[0], deploy.PRODUCTION)
        self.assertEqual([step[0] for step in steps.mock_calls], ["build", "prepare", "publish"])
        discover.assert_not_called()
        self.assertEqual(steps.build.call_args.args[0], [
            "custom cli", "build", "--target", "web", "--release", "--precompress",
            f"--path={deploy.WEBSITE}", "--libdev",
        ])
        self.assertTrue(steps.build.call_args.kwargs["check"])
        self.assertEqual(steps.build.call_args.kwargs["env"]["PAX_WASM_BINDGEN"], "custom bindgen")
        self.assertEqual(steps.build.call_args.kwargs["env"]["PAX_WORKSPACE_ROOT"], str(deploy.WEBSITE.parent))
        self.assertEqual(steps.prepare.call_args.args[0], deploy.WEBSITE / ".pax/build/release/web")

    def test_failed_build_never_promotes_previous_output(self):
        with patch.object(sys, "argv", ["deploy", "--publish"]), \
                patch.object(deploy, "build_release", side_effect=subprocess.CalledProcessError(1, "build")), \
                patch.object(deploy, "prepare") as prepare, patch.object(deploy, "publish") as publish, \
                self.assertRaises(subprocess.CalledProcessError):
            deploy.main(deploy.PRODUCTION)
        prepare.assert_not_called()
        publish.assert_not_called()

    def test_dry_run_and_explicit_web_dir_never_rebuild(self):
        for args in ([], ["--dry-run"], ["--publish", "--web-dir", "other build"],
                     ["--web-dir=other build", "--publish"]):
            with self.subTest(args=args), patch.object(sys, "argv", ["deploy", *args]), \
                    patch.object(deploy, "build_release") as build, \
                    patch.object(deploy, "prepare", return_value=("/test/", [], [])) as prepare, \
                    patch.object(deploy, "publish") as publish, patch.object(deploy, "verify_blog"):
                deploy.main(deploy.STAGING)
                build.assert_not_called()
                self.assertEqual(publish.called, "--publish" in args)
                expected = Path("other build") if publish.called else deploy.WEBSITE / ".pax/build/release/web"
                self.assertEqual(prepare.call_args.args[0], expected)


class WebsiteRelease(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        env = patch.dict(os.environ, {
            "PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID": "test-staging",
            "PAX_STAGING_S3_BUCKET": "staging-assets",
            "PAX_WEBSITE_S3_BUCKET": "production-assets",
            "PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID": "test-website",
        })
        env.start()
        self.addCleanup(env.stop)
        self.web = self.base / "web"
        self.html = ('<html><head><base href="/"></head><body>'
                     '<div id="mount"><div data-pax-default-loader role="status"></div></div>'
                     '<div id="pax-page-text"><article>Page text</article></div>'
                     '<script src="pax-interface-web.js" ></script>'
                     '<script>const url = new URL("pax-cartridge", document.baseURI);</script>'
                     '</body></html>')
        for key in delivery.RUNTIME - delivery.ENCODINGS.keys():
            self.write(key, key)
        self.compress()
        self.write("pax-cartridge.js", "import {f} from './snippets/nested/init.js';")
        self.write("snippets/nested/init.js", "export const f = 1")
        self.write("route-metadata.json", json.dumps({"routes": [
            {"concrete_path": "/"}, {"concrete_path": "/future/demo"}, {"concrete_path": None},
            {"concrete_path": "/ai", "metadata": {"markdown": "ai.md"}}]}))
        self.write("index.html", self.html)
        self.write("future/demo/index.html", self.html)
        self.write("ai/index.html", "<html><head></head><body>Static AI guide</body></html>")
        self.write("blog/index.html", "Unpublished local draft")

    def write(self, key, text):
        path = self.web / key
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def prepare(self):
        work = Path(tempfile.mkdtemp(dir=self.base))
        return work, *deploy.prepare(self.web, work)

    def compress(self, level=6):
        subprocess.run(["node", "-e", """
            const fs = require('node:fs'), z = require('node:zlib');
            for (const file of process.argv.slice(2)) {
                const bytes = fs.readFileSync(file);
                fs.writeFileSync(file + '.gz', z.gzipSync(bytes, {level: Number(process.argv[1])}));
                fs.writeFileSync(file + '.br', z.brotliCompressSync(bytes));
            }
        """, str(level), *(self.web / name for name in delivery.delivery_files(self.web)[0])], check=True)

    def test_route_modules_share_one_verified_release_prefix(self):
        for suffix in ("", ".br", ".gz"):
            (self.web / ("split_application.wasm" + suffix)).unlink()
        graph = {"pax_0": ["split_pax_0.wasm", 8, ["__chunk_2"]],
                 "pax_1": ["split_pax_1.wasm", 8, ["__chunk_2"]],
                 "__chunk_2": ["chunk_2.wasm", 8, []]}
        for name, _, _ in graph.values():
            self.write(name, "wasmdata")
        self.write(delivery.GRAPH, json.dumps(graph))
        self.compress()
        work, prefix, _, public = self.prepare()
        files = {obj["name"]: obj for obj in delivery.runtime_objects(work / "runtime")}
        for name, _, _ in graph.values():
            self.assertNotIn(name, public)
            self.assertEqual(files[name + ".br"]["contentEncoding"], "br")
            self.assertEqual(files[name + ".gz"]["contentType"], "application/wasm")
        self.write("chunk_2.wasm", "newbytes")
        self.compress()
        self.assertNotEqual(prefix, self.prepare()[1])
        graph["pax_1"][0] = "../outside.wasm"
        self.write(delivery.GRAPH, json.dumps(graph))
        with self.assertRaisesRegex(ValueError, "Invalid module"):
            self.prepare()

    def test_rejects_malformed_or_duplicate_dependencies_before_staging(self):
        self.write("split_pax_0.wasm", "wasmdata")
        self.write("chunk_2.wasm", "wasmdata")
        for row in [
            None,
            ["split_pax_0.wasm", True, []],
            ["split_pax_0.wasm", 8, ["__chunk_2", "__chunk_2"]],
            ["split_pax_0.wasm", 8, [None]],
            ["split_pax_0.wasm", 8, ["pax_0"]],
            ["split_pax_0.wasm", 8, ["__chunk_3"]],
        ]:
            with self.subTest(row=row):
                graph = {"pax_0": row, "__chunk_2": ["chunk_2.wasm", 8, []]}
                self.write(delivery.GRAPH, json.dumps(graph))
                with self.assertRaisesRegex(ValueError, "module|dependency"):
                    delivery.delivery_files(self.web)

    def test_cache_key_and_all_route_entries(self):
        work, prefix, entries, public = self.prepare()
        self.assertEqual(set(entries), {"index.html", "future/demo/index.html"})
        for name in entries:
            html = (work / "entries" / name).read_text()
            for key in ("pax-interface-web.css", "pax-interface-web.js", "pax-cartridge"):
                self.assertEqual(html.count(f'"{prefix}{key}"'), 1)
            sheet = html.index(f'<link rel="stylesheet" href="{prefix}pax-interface-web.css">')
            self.assertLess(html.index('data-pax-default-loader'), sheet)
            self.assertLess(html.index('</article>'), sheet)
            self.assertLess(sheet, html.index(f'<script src="{prefix}pax-interface-web.js"'))
            self.assertNotIn('pax-interface-web.css', html.partition('</head>')[0])
            self.assertEqual((self.web / name).read_text(), self.html)
        for key in ("entries/index.html", "entries/future/demo/index.html", "public/ai/index.html"):
            html = (work / key).read_text()
            self.assertEqual(html.count("googletagmanager.com/gtag/js"), 1)
            self.assertNotIn("consent.js", html)
        self.assertFalse((work / "public/site-analytics").exists())
        self.assertTrue((work / "runtime/snippets/nested/init.js").is_file())
        self.assertFalse((work / "public/pax-interface-web.css").exists())
        self.assertEqual(set(public), {"ai/index.html", "route-metadata.json"})
        self.assertRegex(prefix, r"^/_pax/releases/v2/[0-9a-f]{64}/$")
        for key in delivery.ENCODINGS:
            self.assertEqual((work / "runtime" / key).read_bytes(), (self.web / key).read_bytes())
            self.assertFalse((work / "public" / key).exists())
        self.write("index.html", self.html + "<p>New copy</p>")
        self.assertEqual(prefix, self.prepare()[1])
        for key in ("pax-interface-web.css", "split_application.wasm", "snippets/nested/init.js"):
            self.write(key, "new bytes")
            self.compress()
            updated = self.prepare()[1]
            self.assertNotEqual(prefix, updated)
            prefix = updated
        self.compress(level=1)
        self.assertNotEqual(prefix, self.prepare()[1])

    def test_rejects_partial_stale_and_corrupt_variants_before_upload(self):
        for name in delivery.ENCODINGS:
            path = self.web / name
            original = path.read_bytes()
            path.unlink()
            with self.assertRaisesRegex(ValueError, "--precompress"):
                self.prepare()
            path.write_bytes(b"corrupt")
            with self.assertRaises(subprocess.CalledProcessError):
                self.prepare()
            path.write_bytes(original)
        self.write("split_application.wasm", "different application")
        with self.assertRaises(subprocess.CalledProcessError):
            self.prepare()

    def test_entry_without_preview_still_has_one_versioned_sheet_before_the_script(self):
        entry = self.html.replace('<div data-pax-default-loader role="status"></div>', '')
        self.write("index.html", entry)
        work, prefix, _, _ = self.prepare()
        html = (work / "entries/index.html").read_text()
        self.assertNotIn('data-pax-default-loader', html)
        self.assertEqual(html.count("pax-interface-web.css"), 1)
        self.assertLess(html.index(prefix + "pax-interface-web.css"), html.index(prefix + "pax-interface-web.js"))

    def test_incomplete_artifacts_and_unknown_bootstrap_fail_closed(self):
        self.write("future/demo/index.html", self.html.replace("</head>", '<link href="pax-interface-web.css"></head>'))
        with self.assertRaisesRegex(ValueError, "already references the runtime stylesheet"):
            self.prepare()
        self.write("future/demo/index.html", self.html.replace("<body>", '<body><link href="pax-interface-web.css">'))
        with self.assertRaisesRegex(ValueError, "already references the runtime stylesheet"):
            self.prepare()
        self.write("future/demo/index.html", self.html.replace('js" ></script>', 'js" async></script>'))
        with self.assertRaisesRegex(ValueError, "interface script in the body"):
            self.prepare()
        self.write("future/demo/index.html", self.html.replace("pax-interface-web.js", "other.js"))
        with self.assertRaisesRegex(ValueError, "future/demo/index.html"):
            self.prepare()
        self.write("future/demo/index.html", self.html)
        (self.web / "snippets/nested/init.js").unlink()
        with self.assertRaisesRegex(ValueError, "missing runtime import"):
            self.prepare()

    def test_production_adds_analytics_once_per_document(self):
        self.write("ai/index.html", "<html><head></head><body>AI guide</body></html>")
        output = self.base / "production"
        assemble(self.web, output)
        for name in ("index.html", "future/demo/index.html", "ai/index.html"):
            html = (output / name).read_text()
            self.assertEqual(html.count("googletagmanager.com/gtag/js"), 1)
            self.assertNotIn("consent.js", html)
            self.assertNotIn("consent.js", (self.web / name).read_text())
        self.assertFalse((output / "site-analytics").exists())
        self.assertFalse((output / "blog").exists())
        with self.assertRaisesRegex(ValueError, "new output"):
            assemble(self.web, output)

    def test_production_plan_uploads_only_matching_immutable_runtime_then_verifies(self):
        output = self.base / "production"
        assemble(self.web, output)
        with patch.object(delivery, "publish_runtime") as upload:
            plan = delivery.production(output)
            upload.assert_not_called()
        prefix = plan["prefix"]
        self.assertEqual(prefix, self.prepare()[1])
        self.assertEqual({o["name"]: o["contentEncoding"] for o in plan["objects"] if "contentEncoding" in o},
                         delivery.ENCODINGS)
        calls, transport = self.publisher()
        with transport, self.assertRaisesRegex(ValueError, "alias or origin"):
            delivery.production(output, publish=True)
        self.assertFalse(any("cp" in args for args in calls))
        calls, transport = self.publisher(alias="www.pax.dev", origin="production-assets.s3-website-us-west-2.amazonaws.com")
        with transport:
            delivery.production(output, publish=True)
        config, = [args for args in calls if "get-distribution-config" in args]
        self.assertIn("test-website", config)
        destinations = [args[args.index("cp") + 2] for args in calls if "cp" in args]
        self.assertEqual(destinations, [f"s3://production-assets{prefix}{o['name']}" for o in plan["objects"]])
        self.assertEqual(calls[-1][-3:], ["--base-url", f"https://www.pax.dev{prefix}", "--require-br"])
        (output / prefix.strip("/") / "pax-interface-web.js").write_text("changed")
        with self.assertRaisesRegex(ValueError, "release hash"):
            delivery.production(output)

    def test_missing_distribution_stops_before_aws(self):
        prepared = self.prepare()
        calls, transport = self.publisher()
        with transport, patch.dict(os.environ, {"PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID": ""}):
            with self.assertRaisesRegex(ValueError, "PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID"):
                deploy.publish(deploy.STAGING, *prepared)
        self.assertEqual(calls, [])

    def publisher(self, fail_on=None, origin_path="", alias=deploy.STAGING.hostname,
                  origin="staging-assets.s3-website-us-east-1.amazonaws.com"):
        calls = []

        def run(args, **kwargs):
            calls.append(args)
            if fail_on and fail_on in args:
                raise subprocess.CalledProcessError(1, args)
            response = {"DistributionConfig": {"Aliases": {"Items": [alias]}, "Origins": {"Items": [{
                "DomainName": origin, "OriginPath": origin_path}]}}}
            return subprocess.CompletedProcess(args, 0, stdout=json.dumps(response) if "get-distribution-config" in args else "id")
        return calls, patch.object(deploy.subprocess, "run", side_effect=run)

    def test_promote_last_keep_old_releases_and_invalidate_directory_aliases(self):
        prepared = self.prepare()
        calls, transport = self.publisher()
        with transport:
            deploy.publish(deploy.STAGING, *prepared)
        uploads = [args[args.index("cp") + 2:] for args in calls if "cp" in args]
        runtime = [u for u in uploads if delivery.IMMUTABLE in u]
        self.assertTrue(all(prepared[1] in u[0] for u in runtime))
        self.assertEqual(uploads[:len(runtime)], runtime)
        self.assertIn("application/wasm", next(u for u in runtime if u[0].endswith("split_application.wasm")))
        for name in (*delivery.MODULES, *delivery.ENCODINGS):
            obj, = [u for u in runtime if u[0] == f"s3://staging-assets{prepared[1]}{name}"]
            self.assertEqual(obj[obj.index("--content-type") + 1], "application/wasm")
            if name in delivery.ENCODINGS:
                self.assertEqual(obj[obj.index("--content-encoding") + 1], delivery.ENCODINGS[name])
            else:
                self.assertNotIn("--content-encoding", obj)
        verify, = [i for i, args in enumerate(calls) if "--require-br" in args]
        self.assertEqual(calls[verify][-2], f"https://{deploy.STAGING.hostname}{prepared[1]}")
        self.assertLess(verify, next(i for i, args in enumerate(calls) if deploy.MUTABLE in args))
        self.assertEqual(uploads[-1][0], "s3://staging-assets/index.html")
        self.assertIn(deploy.MUTABLE, uploads[-1])
        self.assertFalse(any("--delete" in args for args in calls))
        invalidation = next(args for args in calls if "create-invalidation" in args)
        self.assertEqual(invalidation[invalidation.index("--distribution-id") + 1], "test-staging")
        self.assertEqual(set(invalidation[invalidation.index("--paths") + 1:invalidation.index("--query")]),
                         {"/", "/index.html", "/future/demo", "/future/demo/", "/future/demo/index.html",
                          "/ai", "/ai/", "/ai/index.html", "/route-metadata.json"})
        self.assertIn("invalidation-completed", calls[-1])

    def test_production_uses_only_its_own_origin_and_promotes_homepage_last(self):
        self.write("apps/rust/index.html", "Independently published")
        prepared = self.prepare()
        work, prefix, _, public = prepared
        self.assertFalse((work / "public/blog").exists())
        self.assertFalse((work / "public/apps/rust").exists())
        self.assertNotIn("apps/rust/index.html", public)
        calls, transport = self.publisher(alias="www.pax.dev", origin="production-assets.s3-website-us-west-2.amazonaws.com")
        with transport, patch.dict(os.environ, {"PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID": ""}):
            deploy.publish(deploy.PRODUCTION, *prepared)
        for args in calls:
            if args[0] == "aws":
                self.assertEqual(args[args.index("--region") + 1], "us-west-2")
                if "cloudfront" in args:
                    self.assertIn("test-website", args)
            self.assertNotIn("--delete", args)
            self.assertNotIn("staging.pax.dev", " ".join(args))
        verify, = [i for i, args in enumerate(calls) if "--require-br" in args]
        self.assertEqual(calls[verify][-2], f"https://www.pax.dev{prefix}")
        self.assertLess(verify, next(i for i, args in enumerate(calls) if deploy.MUTABLE in args))
        destinations = [args[args.index("cp") + 2] for args in calls if "cp" in args]
        self.assertTrue(all(key.startswith("s3://production-assets/") for key in destinations))
        self.assertEqual(destinations[-2:], ["s3://production-assets/future/demo/index.html",
                                            "s3://production-assets/index.html"])
        invalidation = next(args for args in calls if "create-invalidation" in args)
        self.assertIn("/", invalidation)
        self.assertFalse(any(path.startswith(("/apps/", "/blog", "/_pax/", "/*")) for path in invalidation))
        self.assertIn("invalidation-completed", calls[-1])

    def test_production_rejects_staging_and_stops_on_verification_failure(self):
        prepared = self.prepare()
        for options, error in (({}, ValueError), (
                {"alias": "www.pax.dev", "origin": "production-assets.s3-website-us-west-2.amazonaws.com",
                 "fail_on": "--require-br"}, subprocess.CalledProcessError)):
            calls, transport = self.publisher(**options)
            with transport, self.assertRaises(error):
                deploy.publish(deploy.PRODUCTION, *prepared)
            self.assertFalse(any(deploy.MUTABLE in args or "create-invalidation" in args for args in calls))
            if error is ValueError:
                self.assertFalse(any("cp" in args for args in calls))

    def test_no_promotion_after_origin_mismatch_or_upload_failure(self):
        prepared = self.prepare()
        for options, error in (({"origin_path": "/www"}, ValueError),
                               ({"alias": "www.pax.dev"}, ValueError),
                               ({"fail_on": "application/wasm"}, subprocess.CalledProcessError),
                               ({"fail_on": "--require-br"}, subprocess.CalledProcessError)):
            calls, transport = self.publisher(**options)
            with transport, self.assertRaises(error):
                deploy.publish(deploy.STAGING, *prepared)
            self.assertFalse(any(deploy.MUTABLE in args or "create-invalidation" in args for args in calls))

    def test_blog_smoke_rejects_website_fallback_or_invalid_cartridge(self):
        def response(mime, body):
            result = io.BytesIO(body)
            result.headers = Message()
            result.headers["Content-Type"] = mime
            return result

        with patch.object(deploy, "urlopen", return_value=response("text/html", b"Pax website")):
            with self.assertRaisesRegex(ValueError, "blog index"):
                deploy.verify_blog(deploy.STAGING)
        with patch.object(deploy, "urlopen", side_effect=[
            response("text/html", b'<div data-pax-header-mount></div><script src="pax-header.js"></script>'),
            response("text/javascript", b""),
            response("application/wasm", b"<html>"),
        ]):
            with self.assertRaisesRegex(ValueError, "Wasm header cartridge"):
                deploy.verify_blog(deploy.STAGING)

    def test_abbreviation_cannot_bypass_launcher_preflight(self):
        with patch.object(sys, "argv", ["deploy", "--pub"]), patch.object(sys, "stderr", io.StringIO()), \
                patch.object(deploy, "prepare") as prepare, self.assertRaises(SystemExit) as error:
            deploy.main(deploy.STAGING)
        self.assertEqual(error.exception.code, 2)
        prepare.assert_not_called()

    def test_blog_check_runs_after_publish_not_during_dry_run(self):
        calls = []
        for mode in ("--dry-run", "--publish"):
            with patch.object(sys, "argv", ["deploy", "--web-dir", str(self.web), mode]), \
                    patch.object(deploy, "publish", side_effect=lambda *_: calls.append("publish")), \
                    patch.object(deploy, "verify_blog", side_effect=lambda site: calls.append("check")):
                deploy.main(deploy.STAGING)
            self.assertEqual(calls, ["publish", "check"] if mode == "--publish" else [])


if __name__ == "__main__":
    unittest.main()
