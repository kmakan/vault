"""Дополняет статью «Боты» на сайте: каталог ботов и свой агент (0.1.318).

Идемпотентно: если блок уже есть — ничего не делает. Применяется к обеим
редакциям (`vault-msg.ru` — русский текст, `vault-msg.tech` — английский),
потому что перевод статьи ведётся здесь же, а не отдельным импортом.

Запуск:
    cd sfera-site && .venv/bin/python scripts/update_bots_doc.py
"""

import os
import sys

BASE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, BASE)
os.environ.setdefault("DJANGO_SETTINGS_MODULE", "config.settings")

import django  # noqa: E402

django.setup()

from apps.docs.models import DocPage  # noqa: E402

RU = """<p><b>Каталог ботов (версия 0.1.318, на модерации).</b> В приложении появился экран
«Каталог ботов»: список ботов с описанием и владельцем. Каталог приходит подписанным —
если подпись не сходится, экран честно скажет об этом и ничего не покажет. Платное
размещение в каталоге помечается плашкой «реклама»: это не рекомендация проекта, а
оплаченное место. Добавление бота из каталога — обычное приглашение в контакты, никаких
особых прав оно не даёт.</p>
<p><b>Свой агент (версия 0.1.318, на модерации).</b> Бот может отвечать не «заготовкой», а
вашим ассистентом: Hermes, OpenCode или OpenClaw на вашей машине получают письмо, думают
и отвечают в том же E2E-канале. Настраивается на стороне владельца бота; собеседник
видит обычный чат. Ответ приходит с задержкой ассистента — это работа вашей машины, а не
задержка доставки Vault.</p>
<p><b>Чего в боте нет.</b> Он не получает доступ к вашим другим контактам, не читает вашу
переписку с людьми и не действует от вашего имени: у бота своя почта и свой ключ.</p>"""

EN = """<p><b>Bot catalog (version 0.1.318, in review).</b> The app now has a “Bot catalog” screen:
bots with a description and an owner. The catalog arrives signed — if the signature does
not match, the screen says so plainly and shows nothing. Paid placement in the catalog is
marked “advertisement”: it is a paid slot, not a project recommendation. Adding a bot from
the catalog is an ordinary contact invitation; it grants no special rights.</p>
<p><b>Your own agent (version 0.1.318, in review).</b> A bot can answer with your assistant
instead of a canned reply: Hermes, OpenCode or OpenClaw on your machine receive the letter,
think and answer in the same E2E channel. It is configured on the bot owner’s side; the
person chatting sees an ordinary conversation. Replies arrive with your assistant’s latency —
that is your machine working, not Vault delaying delivery.</p>
<p><b>What a bot cannot do.</b> It gets no access to your other contacts, does not read your
conversations with people and does not act on your behalf: a bot has its own mailbox and its
own key.</p>"""

VARIANTS = (
    ("vault-msg.ru", RU, "Каталог ботов"),
    ("vault-msg.tech", EN, "Bot catalog"),
)


def main() -> int:
    touched = 0
    for domain, addition, marker in VARIANTS:
        page = DocPage.objects.filter(
            site__domain=domain, product="vault", slug="faq-bots"
        ).first()
        if page is None:
            print(f"{domain}: статьи faq-bots нет — пропуск")
            continue
        if marker in (page.body_html or ""):
            print(f"{domain}: блок уже есть")
            continue
        page.body_html = (page.body_html or "") + addition
        page.save(update_fields=["body_html"])
        touched += 1
        print(f"{domain}: дополнено, символов {len(page.body_html)}")
    return 0 if touched >= 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
