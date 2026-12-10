"""Наполнение страницы /sfera на сайте (ru + en).

Запуск: .venv/bin/python scripts/fill_sfera_page.py
Идемпотентно: перезаписывает title/subtitle/seo/body_html у страницы slug='sfera'.
"""
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
os.environ.setdefault("DJANGO_SETTINGS_MODULE", "config.settings")
import django  # noqa: E402

django.setup()

from apps.pages.models import Page  # noqa: E402

RU = """
<p class="lead">Sfera — вторая часть проекта Vault: распределённая социальная сеть,
у которой нет сервера с вашей лентой. Ключ и данные живут на устройстве, а передаются
они через обычную почту. Магазин приложений здесь — только витрина; мы не собираем
профили, не считаем «вовлечённость» и не показываем рекламу.</p>

<h2>Чем Sfera отличается от обычной соцсети</h2>
<ul>
  <li><strong>Нет сервера с вашим контентом.</strong> Лента, профиль и файлы лежат на
  вашем устройстве. Нам их физически некуда положить: у проекта нет базы пользователей.</li>
  <li><strong>Ключ у вас.</strong> Личность в Sfera — это ключ, сгенерированный на
  устройстве. Подпись поста проверяется у получателя, а не «на сервере».</li>
  <li><strong>Почта — транспорт, а не аккаунт.</strong> Ваш ящик пересылает письма
  с зашифрованным содержимым; провайдер видит факт письма, адреса и время, но не текст.</li>
  <li><strong>Контакты — по приглашению.</strong> Автоматического поиска людей по
  адресу почты нет: Sfera не превращается в глобальный каталог.</li>
</ul>

<h2>Как начать</h2>
<ol>
  <li><strong>Установите приложение</strong> — сборки для Android и Linux готовы;
  публикация в RuStore на подходе.</li>
  <li><strong>Создайте ключ</strong> — он генерируется на устройстве и никуда не
  отправляется. Сохраните резервную копию: восстановления «по почте» не будет.</li>
  <li><strong>Укажите почтовый ящик</strong> — он станет транспортом. Для Sfera лучше
  отдельный ящик и пароль приложения.</li>
  <li><strong>Добавьте контакты</strong> — обменяйтесь кодами приглашений. Заявка
  подписывается ключом и привязывается к выданному коду, поэтому подставить чужое имя
  или прислать заявку по чужому приглашению нельзя.</li>
</ol>

<h2>Что можно делать</h2>
<ul>
  <li><strong>Лента и обсуждения</strong> — посты, комментарии, реакции; видно только
  тем, кому вы разрешили.</li>
  <li><strong>Сферы</strong> — круги получателей: личное видят лишь выбранные люди,
  публичное — все, кому вы дали ссылку.</li>
  <li><strong>Публичные страницы</strong> — для тех, кто пишет для всех; их можно
  читать даже без установки приложения.</li>
  <li><strong>Файлы и профиль</strong> — вложения шифруются до записи, аватар и
  описание хранятся локально.</li>
  <li><strong>Жалоба и блокировка</strong> — на каждый пост можно пожаловаться
  оператору, а автора — заблокировать; блокировка сохраняется после перезапуска.</li>
</ul>

<h2>Связка с Vault</h2>
<p>Sfera и <a href="/vault">Vault</a> — один проект и один ключ на устройстве:
свяжите приложения по QR-коду, и контакты, профиль и подписи подтянутся сами.
Sfera работает и без Vault, но вместе они дают общий список контактов и единый
профиль.</p>

<h2>Честно о границах</h2>
<ul>
  <li>Публичный пост публичен: его прочитает любой, кому вы дали ссылку, и он не
  защищён сквозным шифрованием.</li>
  <li>Потеря ключа устройства — потеря личности в Sfera. Восстановления нет, потому
  что ключ есть только у вас.</li>
  <li>Почтовый провайдер видит метаданные: адреса, время, размер письма.</li>
  <li>Доставка идёт через ваш ящик: если почта не ходит, не ходит и лента.</li>
</ul>

<h2>Документация</h2>
<p>Подробные инструкции — <a href="/sfera/docs">руководство Sfera</a>: установка и
первый запуск, настройка почты, контакты и приглашения, лента и блокировка,
хранилище и профиль, публичные каналы, приватность и что делать, если что-то
не работает. Руководство Vault — <a href="/vault/docs">здесь</a>.</p>
"""

EN = """
<p class="lead">Sfera is the second half of the Vault project: a distributed social
network with no server holding your feed. The key and the data live on your device and
travel over ordinary email. The app store is only a shop window: we keep no profiles,
count no “engagement” and show no ads.</p>

<h2>How Sfera differs from a usual social network</h2>
<ul>
  <li><strong>No server with your content.</strong> Feed, profile and files stay on your
  device. We have nowhere to put them: the project has no user database.</li>
  <li><strong>The key is yours.</strong> Identity in Sfera is a key generated on the
  device; post signatures are verified by the recipient, not “on the server”.</li>
  <li><strong>Email is transport, not an account.</strong> Your mailbox relays messages
  with encrypted content; the provider sees the fact of a message, addresses and time,
  but not the text.</li>
  <li><strong>Contacts come by invitation.</strong> There is no search by email address:
  Sfera does not become a global directory.</li>
</ul>

<h2>Getting started</h2>
<ol>
  <li><strong>Install the app</strong> — Android and Linux builds are ready; the RuStore
  release is being prepared.</li>
  <li><strong>Create a key</strong> — generated on the device, never sent anywhere. Keep a
  backup: there is no “restore by email”.</li>
  <li><strong>Add a mailbox</strong> — it becomes the transport. For Sfera, prefer a
  dedicated mailbox and an app password.</li>
  <li><strong>Add contacts</strong> — exchange invitation codes. A contact request is
  signed and bound to the code you issued, so nobody can forge a sender or use a
  stranger’s invitation.</li>
</ol>

<h2>What you can do</h2>
<ul>
  <li><strong>Feed and discussions</strong> — posts, comments, reactions; visible only to
  those you allow.</li>
  <li><strong>Spheres</strong> — circles of recipients: personal posts go to chosen
  people, public ones to anyone with the link.</li>
  <li><strong>Public pages</strong> — for those who write for everyone; readable without
  installing the app.</li>
  <li><strong>Files and profile</strong> — attachments are encrypted before they hit disk;
  avatar and bio stay local.</li>
  <li><strong>Report and block</strong> — report a post to the operator, block the author;
  the block survives a restart.</li>
</ul>

<h2>Paired with Vault</h2>
<p>Sfera and <a href="/vault">Vault</a> are one project and one key per device: link them
by QR code and contacts, profile and signatures carry over. Sfera also works on its own,
but together they share one contact list and one profile.</p>

<h2>Honest limits</h2>
<ul>
  <li>A public post is public: anyone with the link can read it, and it is not
  end-to-end encrypted.</li>
  <li>Losing the device key means losing your identity in Sfera. There is no recovery,
  because only you hold the key.</li>
  <li>The mail provider sees metadata: addresses, time, message size.</li>
  <li>Delivery goes through your mailbox: if mail does not flow, the feed does not
  either.</li>
</ul>

<h2>Documentation</h2>
<p>Detailed guides live in the <a href="/sfera/docs">Sfera manual</a>: install and first
run, mail setup, contacts and invitations, feed and blocking, storage and profile, public
channels, privacy, and troubleshooting. The Vault manual is
<a href="/vault/docs">here</a>.</p>
"""

SEO = {
    "vault-msg.ru": (
        "Sfera — распределённая соцсеть на вашей почте",
        "Sfera: лента, сферы и публичные страницы без сервера с вашим контентом. "
        "Часть проекта Vault. Ключ и данные — на устройстве, передача — по почте.",
    ),
    "vault-msg.tech": (
        "Sfera — a distributed social network over email",
        "Sfera: feed, spheres and public pages with no server holding your content. "
        "Part of the Vault project. Key and data stay on your device.",
    ),
}

for domain, body, (seo_title, seo_desc) in (
    ("vault-msg.ru", RU, SEO["vault-msg.ru"]),
    ("vault-msg.tech", EN, SEO["vault-msg.tech"]),
):
    page = Page.objects.get(site__domain=domain, slug="sfera")
    page.title = "Sfera"
    page.subtitle = (
        "Распределённая социальная сеть на вашей почте"
        if domain == "vault-msg.ru"
        else "Distributed social network over ordinary email"
    )
    page.body_html = body.strip()
    page.seo_title = seo_title
    page.seo_description = seo_desc
    page.canonical_path = "/sfera"
    page.is_published = True
    page.save()
    print(f"{domain}: /sfera — {len(page.body_html)} символов HTML")
