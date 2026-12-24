# Set up Telegram alerts

[README](../README.md) · [Features](features.md) · [Why was an alert withheld?](operations.md#why-was-an-alert-withheld)

Alerts are optional. Create a profile with `./edgeforager setup` first. Choose **Local only** during initial setup if you plan to pair a new bot. Use one of the following options for a single private Telegram chat.

## Pair a dedicated bot

1. In Telegram, open [@BotFather](https://t.me/BotFather). Send `/newbot` and follow the prompts. Keep the token private.
2. Send `/setjoingroups` to BotFather, select the new bot and disable group invitations. Leave this dedicated bot disconnected from webhooks and other clients.
3. Run `./edgeforager alerts pair --qr` in a private terminal on the host with `systemd-ask-password` installed. Enter the token only at the hidden prompt. Scan the private QR code with your phone, tap **Start**, then press Enter on the host within five minutes. If there is already a single OpenClaw owner, open the bot and tap **Start** directly. The terminal uses that owner without a QR code.
4. Enter the eight-digit Telegram code in that terminal within five minutes. Pairing replaces the previous destination and selects private reminders. Check **Settings → Alerts** for confirmation.

The QR option reads pending Telegram updates once to match the random Start link. It ignores unrelated messages. To avoid that lookup, tap **Start** and use `./edgeforager alerts pair` with your numeric Telegram ID. Never share the QR code, link, token or verification code.

## Use an existing OpenClaw bot

Run `./edgeforager setup --alerts-only` and select the existing Telegram connection. The default account must use `dmPolicy: "allowlist"`. The sole Telegram sender in `channels.telegram.allowFrom` must match the sole owner in `commands.ownerAllowFrom`. Any default-account override must agree. Group destinations are blocked. The shared bot keeps its existing command permissions.

## Verify delivery and choose when to receive alerts

Run `./edgeforager alerts status` to check the configuration without showing the chat ID. Run `./edgeforager alerts test` to **send one real test message**. Check the private chat on your phone. If delivery fails, confirm you tapped **Start** on the correct bot and check the [Telegram setup requirements](operations.md#private-telegram-alerts).

Start `./edgeforager dashboard` and open [Settings → Alerts](http://127.0.0.1:18895/#/alerts). Choose **Immediate**, **Daily digest** or **Muted**. To save, run `./edgeforager alerts code` on the host and paste the single-use code into **Owner approval** within five minutes. Only people you trust should have access to the host account.

![Telegram delivery options and private reminder preview with an example profile](telegram-alerts.png)

The **Phone preview** shows an example without messaging your chat. Immediate stock and futures alerts include the quote time, move from the reference close and price levels to check on a fresh quote. Base alerts identify the route and the two blocks checked. Private reminders omit these details.

Open **Findings** and select **Start research** if monitoring is off. **Settings → Alerts** shows delivery for each mandate. Every enabled mandate uses the paired chat. Pausing or changing a mandate prevents its pending findings from triggering immediate alerts. Immediate trading reviews require a fresh, validated finding and default to a minimum score of 70 with a one-hour cooldown per market. The daily digest checks the previous 24 hours on the first watch cycle after 08:00 UTC and skips empty days. **Send a private reminder only** hides market details and counts. Telegram still sees the destination and timing.


[Prediction market price alerts](operations.md#prediction-market-price-alerts) check movement and liquidity independently of the analyst score and cooldown. Detailed alerts can include a related article or contract terms. The daily digest counts each qualifying contract once per venue. Private reminders omit the price, article, contract and counts.
