import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from email.message import Message
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import deploy_staging as deploy
import publish_runtime as delivery
from prepare_production import assemble


class StagingRelease(unittest.TestCase):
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
                deploy.publish(*prepared)
        self.assertEqual(calls, [])

    def publisher(self, fail_on=None, origin_path="", alias=deploy.HOST,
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
            deploy.publish(*prepared)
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
        self.assertEqual(calls[verify][-2], f"https://{deploy.HOST}{prepared[1]}")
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

    def test_no_promotion_after_origin_mismatch_or_upload_failure(self):
        prepared = self.prepare()
        for options, error in (({"origin_path": "/www"}, ValueError),
                               ({"alias": "www.pax.dev"}, ValueError),
                               ({"fail_on": "application/wasm"}, subprocess.CalledProcessError),
                               ({"fail_on": "--require-br"}, subprocess.CalledProcessError)):
            calls, transport = self.publisher(**options)
            with transport, self.assertRaises(error):
                deploy.publish(*prepared)
            self.assertFalse(any(deploy.MUTABLE in args or "create-invalidation" in args for args in calls))

    def test_blog_smoke_rejects_website_fallback_or_invalid_cartridge(self):
        def response(mime, body):
            result = io.BytesIO(body)
            result.headers = Message()
            result.headers["Content-Type"] = mime
            return result

        with patch.object(deploy, "urlopen", return_value=response("text/html", b"Pax website")):
            with self.assertRaisesRegex(ValueError, "blog index"):
                deploy.verify_staging_blog()
        with patch.object(deploy, "urlopen", side_effect=[
            response("text/html", b'<div data-pax-header-mount></div><script src="pax-header.js"></script>'),
            response("text/javascript", b""),
            response("application/wasm", b"<html>"),
        ]):
            with self.assertRaisesRegex(ValueError, "Wasm header cartridge"):
                deploy.verify_staging_blog()

    def test_blog_check_runs_after_publish_not_during_dry_run(self):
        calls = []
        for mode in ("--dry-run", "--publish"):
            with patch.object(sys, "argv", ["deploy", "--web-dir", str(self.web), mode]), \
                    patch.object(deploy, "publish", side_effect=lambda *_: calls.append("publish")), \
                    patch.object(deploy, "verify_staging_blog", side_effect=lambda: calls.append("check")):
                deploy.main()
            self.assertEqual(calls, ["publish", "check"] if mode == "--publish" else [])


if __name__ == "__main__":
    unittest.main()
