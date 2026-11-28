from django.contrib.sitemaps.views import sitemap
from django.http import Http404
from django.urls import path

from . import views
from .seo import RobotsView
from .sitemaps import DocSitemap, LegalSitemap, PageSitemap, PublicChannelSitemap

app_name = "core"

sitemaps = {
    "pages": PageSitemap,
    "docs": DocSitemap,
    "legal": LegalSitemap,
    "public-channels": PublicChannelSitemap,
}

urlpatterns = [
    path("health/", views.HealthView.as_view(), name="health"),
    path("site/", views.SiteView.as_view(), name="site"),
]

# Mounted at the site root in config/urls.py.
def host_sitemap(request):
    if getattr(request, "site", None) is None:
        raise Http404("Site is not configured")
    # Django's sitemap view resolves the host independently of our middleware.
    # Loopback preview uses X-Site-Host, so pass an equivalent Host downstream.
    internal_host = request.headers.get("X-Site-Host", "")
    if internal_host and request.get_host().split(":")[0].lower() in {
        "127.0.0.1", "localhost", "::1", "testserver",
    }:
        request.META["HTTP_HOST"] = internal_host
    return sitemap(request, sitemaps, section=request.GET.get("section"))


seo_urlpatterns = [
    path("robots.txt", RobotsView.as_view(), name="robots"),
    path("sitemap.xml", host_sitemap, name="sitemap"),
]
