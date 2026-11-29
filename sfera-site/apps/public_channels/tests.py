"""Contract tests for the public-channel proxy."""

from __future__ import annotations

from unittest.mock import patch
from urllib.error import HTTPError

from django.contrib.sites.models import Site
from django.test import TestCase

from .models import PublicChannelSource


class PublicChannelApiTests(TestCase):
    def setUp(self):
        Site.objects.create(domain="vault-msg.ru", name="Vault")
        self.source = PublicChannelSource.objects.create(
            name="test",
            base_url="http://127.0.0.1:8095",
            is_enabled=True,
        )

    @patch("apps.public_channels.views.fetch_verified")
    def test_list_returns_verified_channel_summaries(self, fetch):
        fetch.return_value = {
            "channels": [
                {
                    "id": "news",
                    "title": "Новости",
                    "description": "Описание",
                    "creator_fp": "aa:bb",
                    "created_at": 100,
                    "posts": 1,
                    "latest_ts": 200,
                }
            ]
        }
        response = self.client.get("/api/v1/public/channels/")
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json()["channels"][0]["id"], "news")
        fetch.assert_called_once_with("/sfera/public/channels")

    def test_public_media_is_bounded_and_uses_safe_headers(self):
        class Upstream:
            status = 200
            headers = {"Content-Type": "image/png"}

            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def read(self, _limit):
                return b"public-image"

        with patch("apps.public_channels.views.urllib.request.urlopen", return_value=Upstream()) as fetch:
            response = self.client.get(f"/api/v1/public/media/{'a' * 64}/")
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.content, b"public-image")
        self.assertEqual(response["X-Content-Type-Options"], "nosniff")
        self.assertIn("sandbox", response["Content-Security-Policy"])
        fetch.assert_called_once()

    def test_public_media_forwards_byte_range(self):
        class Upstream:
            status = 206
            headers = {
                "Content-Type": "video/mp4",
                "Content-Range": "bytes 2-5/10",
                "Content-Length": "4",
            }

            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def read(self, _limit):
                return b"2345"

        with patch("apps.public_channels.views.urllib.request.urlopen", return_value=Upstream()) as fetch:
            response = self.client.get(
                f"/api/v1/public/media/{'a' * 64}/",
                HTTP_RANGE="bytes=2-5",
            )
        self.assertEqual(response.status_code, 206)
        self.assertEqual(response.content, b"2345")
        self.assertEqual(response["Content-Range"], "bytes 2-5/10")
        self.assertEqual(response["Accept-Ranges"], "bytes")
        self.assertEqual(fetch.call_args.args[0].headers["Range"], "bytes=2-5")

    def test_media_rejects_unsafe_id_and_missing_upstream(self):
        self.assertEqual(self.client.get("/api/v1/public/media/not-a-hash/").status_code, 404)
        with patch("apps.public_channels.views.urllib.request.urlopen", side_effect=HTTPError("", 404, "", {}, None)):
            response = self.client.get(f"/api/v1/public/media/{'a' * 64}/")
        self.assertEqual(response.status_code, 502)

    def test_active_document_is_not_reflected_by_media_proxy(self):
        class Upstream:
            headers = {"Content-Type": "image/svg+xml"}

            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

        with patch("apps.public_channels.views.urllib.request.urlopen", return_value=Upstream()):
            response = self.client.get(f"/api/v1/public/media/{'a' * 64}/")
        self.assertEqual(response.status_code, 502)

    @patch("apps.public_channels.views.fetch_verified")
    def test_detail_returns_signed_feed_shape(self, fetch):
        fetch.return_value = {
            "v": 1,
            "channel": {"id": "news", "title": "Новости", "description": ""},
            "posts": [
                {
                    "post": {"id": "post-1", "ts": 200, "body": "Привет"},
                    "sig": "test-signature",
                }
            ],
        }
        response = self.client.get("/api/v1/public/channels/news/")
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json()["posts"][0]["post"]["body"], "Привет")
        fetch.assert_called_once_with("/sfera/public/channels/news")

    @patch("apps.public_channels.views.fetch_verified")
    def test_comments_use_the_verified_rust_contract(self, fetch):
        fetch.return_value = {"v": 1, "post_id": "a" * 64, "comments": []}
        response = self.client.get(f"/api/v1/public/channels/comments/news/{'a' * 64}/")
        self.assertEqual(response.status_code, 200)
        fetch.assert_called_once_with(f"/sfera/public/comments/news/{'a' * 64}")
        self.assertEqual(self.client.get("/api/v1/public/channels/comments/news/not-a-hash/").status_code, 404)

    @patch("apps.public_channels.views.fetch_verified", side_effect=ConnectionError)
    def test_comment_upstream_failure_is_explicit(self, _fetch):
        response = self.client.get(f"/api/v1/public/channels/comments/news/{'a' * 64}/")
        self.assertEqual(response.status_code, 503)

    @patch("apps.public_channels.views.fetch_verified", side_effect=ConnectionError)
    def test_upstream_failure_is_not_an_empty_catalog(self, _fetch):
        response = self.client.get("/api/v1/public/channels/")
        self.assertEqual(response.status_code, 503)
        self.assertEqual(response.json()["error"]["code"], "unavailable")

    @patch("apps.core.sitemaps.fetch_verified")
    def test_sitemap_contains_public_channel(self, fetch):
        fetch.return_value = {"channels": [{"id": "news", "title": "Новости"}]}
        response = self.client.get("/sitemap.xml", HTTP_HOST="vault-msg.ru")
        self.assertEqual(response.status_code, 200)
        self.assertIn("/sfera/channels/news", response.content.decode())
