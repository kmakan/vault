"""Import the Sfera user guide markdown into DocPage rows.

The guide stays in git as the source of truth. This command splits it by
level-2 headings, turns each section into a documentation page, and keeps the
original markdown for future exports.

Usage:
    python manage.py import_sfera_docs \
        --source ../sfera/docs/USER-GUIDE-DRAFT.md
"""

from __future__ import annotations

import re
from pathlib import Path

import markdown
from django.contrib.sites.models import Site
from django.core.management.base import BaseCommand, CommandError
from django.db import transaction

from apps.core.models import NavigationItem
from apps.docs.models import DocPage
from apps.pages.models import Page

SLUGS = {
    "1. Что такое Sfera": "what-is-sfera",
    "2. Установка и первый запуск": "getting-started",
    "3. Где Sfera хранит данные": "data-and-backup",
    "4. Настройка почты": "email",
    "5. Интерфейс": "interface",
    "6. Контакты и сферы": "contacts-and-spheres",
    "7. Публикации, лента и обсуждения": "posts-and-feed",
    "8. Профиль и хранилище": "profile-and-storage",
    "9. Публичные каналы": "public-channels",
    "9. Публичные каналы (в разработке)": "public-channels",
    "9.1. Видео: публикация, права и платный доступ": "video",
    "10. Платные каналы и монетизация (планы)": "paid-channels",
    "11. Приватность и безопасность": "privacy",
    "11.1. Новые возможности (декабрь 2026)": "new-features",
    "12. Ограничения текущей версии": "limitations",
    "13. Если что-то не работает": "troubleshooting",
    "14. Словарь": "glossary",
}

EN_SLUGS = {
    "1. What Sfera is": "what-is-sfera",
    "2. Installing and first launch": "getting-started",
    "3. Where Sfera keeps data": "data-and-backup",
    "4. Mail setup": "email",
    "5. Interface": "interface",
    "6. Contacts and spheres": "contacts-and-spheres",
    "7. Posts, feed and discussions": "posts-and-feed",
    "8. Profile and storage": "profile-and-storage",
    "9. Public channels": "public-channels",
    "9.1. Video: publishing, access rights and paid access": "video",
    "10. Paid channels and monetisation (plans)": "paid-channels",
    "11. Privacy and security": "privacy",
    "11.1. New features (December 2026)": "new-features",
    "12. Current limitations": "limitations",
    "13. Troubleshooting": "troubleshooting",
    "14. Glossary": "glossary",
}

# Section 15 is an internal checklist for publishing this very guide; it is
# not user documentation and must not appear on the public site.
EXCLUDED = {"15. Что нужно для публикации этого руководства на сайте"}


def first_paragraph(text: str) -> str:
    for block in re.split(r"\n\s*\n", text):
        clean = block.strip()
        if not clean or clean.startswith(("#", "```", "|", "-", ">", "|")):
            continue
        clean = re.sub(r"[*_`]", "", clean)
        clean = re.sub(r"\s+", " ", clean).strip()
        if clean:
            return clean[:300]
    return ""


class Command(BaseCommand):
    help = "Import the Sfera user guide into documentation pages."

    def add_arguments(self, parser):
        parser.add_argument(
            "--source",
            default=str(Path(__file__).resolve().parents[4] / "sfera/docs/USER-GUIDE-DRAFT.md"),
        )
        parser.add_argument("--domain", default="vault-msg.ru")
        parser.add_argument("--locale", default="ru")

    def handle(self, *args, **options):
        source = Path(options["source"]).resolve()
        if not source.exists():
            raise CommandError(f"Guide not found: {source}")
        text = source.read_text(encoding="utf-8")
        # Русский и английский гайды различаются заголовками: карта slug'ов
        # выбирается по локали, иначе английский импорт молча создаёт 0 страниц.
        slugs = EN_SLUGS if options["locale"] == "en" else SLUGS
        site = Site.objects.get(domain=options["domain"])
        sections = re.split(r"^## ", text, flags=re.MULTILINE)
        imported = 0
        with transaction.atomic():
            DocPage.objects.filter(site=site, product="sfera").delete()
            for order, chunk in enumerate(sections[1:], start=1):
                lines = chunk.splitlines()
                title = lines[0].strip()
                if title in EXCLUDED or not title:
                    continue
                body_md = "\n".join(lines[1:]).strip()
                slug = slugs.get(title)
                if not slug:
                    continue
                body_html = markdown.markdown(
                    body_md,
                    extensions=["extra", "sane_lists"],
                    output_format="html",
                )
                DocPage.objects.create(
                    site=site,
                    product="sfera",
                    slug=slug,
                    title=title.split(". ", 1)[-1],
                    summary=first_paragraph(body_md),
                    body_markdown=body_md,
                    body_html=body_html,
                    version="0.2.0",
                    order=order,
                    is_published=True,
                )
                imported += 1
        self.stdout.write(
            self.style.SUCCESS(f"Imported {imported} Sfera documentation pages for {site.domain}.")
        )
        self.create_landing(site)

    def create_landing(self, site: Site) -> None:
        is_en = site.domain.endswith(".tech")
        title = "Sfera — a social network on your email" if is_en else "Sfera — социальная сеть на вашей почте"
        subtitle = (
            "Distributed social network over ordinary email"
            if is_en
            else "Распределённая социальная сеть на вашей почте"
        )
        description = (
            "Feeds, circles and public channels. Private posts are encrypted for your audience; your data stays with you."
            if is_en
            else "Лента, сферы и публичные каналы Sfera. Личные посты шифруются, данные остаются у вас."
        )
        lead = (
            "Sfera is a separate app: a feed, circles of recipients and public pages. "
            "Private posts are encrypted for the chosen audience; public pages are open by design. "
            "It does not replace Vault chats."
            if is_en
            else "Sfera — отдельное приложение: лента, круги получателей и публичные страницы. "
            "Личные посты шифруются для выбранной аудитории, публичные — открыты по замыслу. "
            "Это не замена чатам Vault."
        )
        card_start = (
            "Installation, first launch, device key and backup."
            if is_en
            else "Установка, первый запуск, ключ устройства и резервная копия."
        )
        card_mail = (
            "SMTP/IMAP, invitations, circles and roles."
            if is_en
            else "SMTP/IMAP, приглашения, сферы и роли."
        )
        card_public = (
            "Create a channel in the app and read its public page on the site."
            if is_en
            else "Создавайте канал в приложении и читайте его публичную страницу на сайте."
        )
        open_guide = "Open the guide" if is_en else "Открыть руководство"
        email_link = "Set up email" if is_en else "Настроить почту"
        all_docs = "All documentation" if is_en else "Все разделы руководства"
        public_catalog = "Public channel directory" if is_en else "Каталог публичных каналов"
        Page.objects.update_or_create(
            site=site,
            slug="sfera",
            defaults={
                "title": "Sfera",
                "subtitle": subtitle,
                "seo_title": title,
                "seo_description": description,
                "canonical_path": "/sfera",
                "body_html": (
                    f'<p class="lead">{lead}</p>'
                    '<div class="cards">'
                    f'<div class="card"><h3>{"Getting started" if is_en else "Начало работы"}</h3>'
                    f'<p>{card_start}</p><p><a class="btn btn-primary" '
                    f'href="/sfera/docs/getting-started">{open_guide}</a></p></div>'
                    f'<div class="card"><h3>{"Email and contacts" if is_en else "Почта и контакты"}</h3>'
                    f'<p>{card_mail}</p><p><a class="btn btn-ghost" href="/sfera/docs/email">{email_link}</a></p></div>'
                    f'<div class="card"><h3>{"Public channels" if is_en else "Публичные каналы"}</h3>'
                    f'<p>{card_public}</p><p><a class="btn btn-ghost" '
                    f'href="/sfera/channels">{public_catalog}</a></p></div>'
                    "</div>"
                    f'<p><a class="btn btn-primary" href="/sfera/docs">{all_docs}</a></p>'
                ),
            },
        )
        NavigationItem.objects.get_or_create(
            site=site,
            location=NavigationItem.Location.HEADER,
            label="Sfera",
            defaults={"url": "/sfera", "order": 100},
        )
        Page.objects.update_or_create(
            site=site,
            slug="sfera-en",
            defaults={"title": "Sfera", "is_published": False},
        )

