---
status: accepted (2026-12-20)
---

# Coy's own OAuth sign-ins open in the system default browser

Sign-ins that Coy itself performs, such as Claude or ChatGPT accounts, open in the user's default browser and return to a loopback redirect, as RFC 8252 prescribes. The default browser may be Chromium-based; it is the user's choice, and Coy neither embeds nor ships it, so this does not breach the WebKit/Blink ban of ADR 0001. Opening these flows in the embedded Servo view was rejected because providers such as Google may block sign-in from browsers embedded in another application; forcing Firefox was rejected because it would make sign-in impossible without Firefox installed.

This decision does not cover site sign-ins during Browser Use, which ADR 0002 hands to the Firefox fallback profile and which still need verification.
