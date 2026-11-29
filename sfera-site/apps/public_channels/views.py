"""Read-only public channel API backed by the verified Rust vitrine."""

from __future__ import annotations

import json
import re
import urllib.error
import urllib.request
from urllib.parse import quote

from django.core.cache import cache
from django.http import HttpResponse
from rest_framework.permissions import AllowAny
from rest_framework.response import Response
from rest_framework.views import APIView

from .models import PublicChannelSource

CHANNEL_ID = re.compile(r"^[A-Za-z0-9._-]{1,64}$")
MEDIA_ID = re.compile(r"^[a-f0-9]{64}$")
CACHE_SECONDS = 30


def configured_source() -> PublicChannelSource | None:
    return PublicChannelSource.objects.filter(is_enabled=True).order_by("id").first()


def unavailable() -> Response:
    return Response(
        {"error": {"code": "unavailable", "message": "Public channel source is unavailable"}},
        status=503,
    )


def source_cache_key(source: PublicChannelSource) -> str:
    return f"{source.pk}:{source.updated_at.timestamp()}"


def fetch_verified(path: str) -> dict:
    """Fetch JSON only from the configured local/trusted vitrine.

    Signature verification belongs to social-public. The channel id is
    validated and URL-quoted before it becomes part of the upstream URL.
    """
    source = configured_source()
    if source is None:
        raise LookupError("Public channel source is not configured")
    url = f"{source.base_url.rstrip('/')}{path}"
    try:
        with urllib.request.urlopen(url, timeout=source.timeout_seconds) as response:
            return json.loads(response.read().decode("utf-8"))
    except (urllib.error.URLError, TimeoutError, ValueError, OSError) as error:
        raise ConnectionError("Public channel source is unavailable") from error


class PublicChannelListView(APIView):
    authentication_classes = []
    permission_classes = [AllowAny]

    def get(self, request):
        source = configured_source()
        if source is None:
            return Response({"channels": []})
        key = f"public-channels:{source_cache_key(source)}"
        cached = cache.get(key)
        if cached is not None:
            return Response(cached)
        try:
            payload = fetch_verified("/sfera/public/channels")
        except (LookupError, ConnectionError):
            return unavailable()
        cache.set(key, payload, CACHE_SECONDS)
        return Response(payload)


class PublicMediaView(APIView):
    authentication_classes = []
    permission_classes = [AllowAny]

    def get(self, request, blob_id: str):
        if not MEDIA_ID.fullmatch(blob_id):
            return Response(status=404)
        source = configured_source()
        if source is None:
            return Response(status=404)
        url = f"{source.base_url.rstrip('/')}/sfera/public/media/{blob_id}"
        headers = {}
        if request.headers.get("Range"):
            headers["Range"] = request.headers["Range"]
        upstream_request = urllib.request.Request(url, headers=headers)
        try:
            with urllib.request.urlopen(upstream_request, timeout=source.timeout_seconds) as upstream:
                content_type = upstream.headers.get("Content-Type", "application/octet-stream")
                # Never reflect an active document into the site's origin.
                if content_type.lower().startswith(("text/html", "application/xhtml", "image/svg")):
                    return Response(status=502)
                data = upstream.read(8 * 1024 * 1024 + 1)
                if len(data) > 8 * 1024 * 1024:
                    return Response(status=502)
                response = HttpResponse(data, content_type=content_type, status=upstream.status)
                response["X-Content-Type-Options"] = "nosniff"
                response["Content-Security-Policy"] = "default-src 'none'; sandbox"
                response["Cache-Control"] = "public, max-age=31536000, immutable"
                response["Accept-Ranges"] = "bytes"
                for name in ("Content-Range", "Content-Length"):
                    if upstream.headers.get(name):
                        response[name] = upstream.headers[name]
                return response
        except urllib.error.HTTPError as error:
            if error.code == 416:
                response = HttpResponse(status=416)
                if error.headers.get("Content-Range"):
                    response["Content-Range"] = error.headers["Content-Range"]
                return response
            return Response(status=502)
        except (urllib.error.URLError, TimeoutError, ValueError, OSError):
            return Response(status=502)


class PublicCommentsView(APIView):
    authentication_classes = []
    permission_classes = [AllowAny]

    def get(self, request, channel_id: str, post_id: str):
        if not CHANNEL_ID.fullmatch(channel_id) or not MEDIA_ID.fullmatch(post_id):
            return Response(status=404)
        if configured_source() is None:
            return Response(status=404)
        try:
            return Response(fetch_verified(f"/sfera/public/comments/{quote(channel_id, safe='')}/{post_id}"))
        except (LookupError, ConnectionError):
            return unavailable()


class PublicChannelView(APIView):
    authentication_classes = []
    permission_classes = [AllowAny]

    def get(self, request, channel_id: str):
        if not CHANNEL_ID.fullmatch(channel_id):
            return Response({"error": {"code": "bad_channel", "message": "Invalid channel id"}}, status=404)
        source = configured_source()
        if source is None:
            return Response({"error": {"code": "not_found", "message": "Public channel not found"}}, status=404)
        key = f"public-channel:{source_cache_key(source)}:{channel_id}"
        cached = cache.get(key)
        if cached is not None:
            return Response(cached)
        try:
            payload = fetch_verified(f"/sfera/public/channels/{quote(channel_id, safe='')}")
        except (LookupError, ConnectionError):
            return unavailable()
        cache.set(key, payload, CACHE_SECONDS)
        return Response(payload)
