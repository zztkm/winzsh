---
title: Brand guidelines
post_slug: brand-guidelines
og_image: og/docs.png
description: The winzsh brand palette and guidelines for using color, contrast, and design tokens.
---

# Brand Color Guidelines

- Version: 1.0
- Status: Adopted
- Scope: Brand colors for the winzsh Windows shell

## 1. Brand philosophy

**Fast. Simple. Friendly.**

winzsh aims to be a fast, simple, approachable shell for Windows. It should feel dependable and lightweight without feeling sterile: a tool that's easy to reach for every day.

### Design principle

**Bold identity. Gentle experience.**

Make the brand's public face clear and memorable. Keep the parts people interact with every day calm and refined.

| Element | Direction |
| --- | --- |
| Palette | Teal & Amber |
| Style | Minimal |
| Neutrals | Teal Neutral |
| Visual direction | Solid × Soft Contrast |

## 2. Core palette

These nine colors make up the official brand palette. Prefer them for the logo, website, README, documentation, social media, and announcement graphics.

Color codes use six-digit sRGB hex notation.

| Color | Hex | Token | Role |
| --- | --- | --- | --- |
| **Ocean Teal** | `#1FA3A3` | `teal-500` | Primary color and brand signature. Feels light, dependable, and refined. |
| **Amber** | `#F2B84B` | `amber-500` | Accent. Adds warmth, approachability, and playfulness. |
| Deep Teal | `#167C7C` | `teal-700` | Dark brand color, for emphasis on light backgrounds. |
| Soft Teal | `#7FD6D2` | `teal-300` | Soft brand color, for emphasis on dark backgrounds. |
| Snow | `#F5F9F9` | `neutral-50` | Soft, light background. |
| Mist | `#E1EBEB` | `neutral-100` | Secondary background and decorative borders. |
| Slate | `#52696B` | `neutral-600` | Secondary text and neutral emphasis. |
| Deep Slate | `#223437` | `neutral-800` | Dark secondary background. |
| Midnight | `#172426` | `neutral-900` | Dark background or primary text on light backgrounds. |

### Ocean Teal

The color people should associate with winzsh. Its balance of blue and green feels modern and approachable. Use it in the logo, in recognizable brand graphics, and for primary emphasis where it has enough contrast.

### Amber

An accent that adds character. Reserve it for elements that deserve special attention, such as part of the logo, a new feature, or release news. Amber is not a designated color for routine actions or warnings.

### Teal Neutral

Neutrals with a slight teal tint. Use them mostly for backgrounds and text to build a consistent look without relying heavily on strong brand colors.

## 3. Extended color scale

For design and development, the Teal, Amber, and Neutral families each have 11 steps. The 33 colors include the nine core colors, leaving 24 additional colors.

Lower numbers are lighter and higher numbers are darker. `50` and `950` mark the two ends of the scale. The numbers indicate order, not equal steps in perceived lightness.

**Bold** values are part of the core palette.

| Step | `teal` | `amber` | `neutral` |
| ---: | --- | --- | --- |
| 50 | `#F0FAFA` | `#FFFAED` | **`#F5F9F9`** |
| 100 | `#D6F2F1` | `#FFF0CC` | **`#E1EBEB`** |
| 200 | `#AFE5E3` | `#FCE2A3` | `#CDDADA` |
| 300 | **`#7FD6D2`** | `#F8D27B` | `#B1C3C4` |
| 400 | `#45BDBB` | `#F5C563` | `#8DA5A7` |
| 500 | **`#1FA3A3`** | **`#F2B84B`** | `#6D8587` |
| 600 | `#198E8E` | `#D99C32` | **`#52696B`** |
| 700 | **`#167C7C`** | `#B77D1E` | `#3A5052` |
| 800 | `#115C5E` | `#936014` | **`#223437`** |
| 900 | `#0B3C3F` | `#68430E` | **`#172426`** |
| 950 | `#072629` | `#3F2708` | `#0C1517` |

Use the extended palette when the core palette does not have the shades or state distinctions you need. Check the existing scale before adding a new brand color.

## 4. Color balance

| Color family | Guideline | Purpose |
| --- | ---: | --- |
| Neutral | 80% | Simplicity, comfort, and breathing room. |
| Teal | 15% | Brand identity and primary emphasis. |
| Amber | 5% | Special emphasis and playfulness. |

The 80 : 15 : 5 ratio is a guide to the overall visual balance, not a strict rule about surface area. Amber is optional. Use teal more boldly where recognition is the goal, such as in logos and announcement graphics.

## 5. Visual direction

### Solid — the public face of the brand

Use clear, solid colors and contrast to create a memorable identity.

- Use for logos, app icons, favicons, social media, and announcement graphics.
- Example: a Midnight symbol on an Ocean Teal background.
- Limit decoration so colors and shapes remain recognizable at small sizes.

### Soft Contrast — the everyday experience

Use soft neutrals for most of the design and add teal or amber only where emphasis helps.

- Use for the official website, documentation, and everyday UI design.
- Light example: Snow background, Midnight text, and Deep Teal accents.
- Dark example: Midnight background, Snow text, and Soft Teal accents.

Favor solid colors, spacing, and contrast over gradients. These guidelines do not prescribe a logo shape or default UI colors.

## 6. Legibility and accessibility

As a rule of thumb, aim for a contrast ratio of at least 4.5:1 for regular text and 3:1 for large text, as specified by WCAG AA. Don't convey important information through color alone. Combine it with text, symbols, or shapes where needed.

The table gives reference ratios calculated from the relative luminance of the specified sRGB values, rounded to two decimal places.

| Foreground | Background | Ratio | Regular text |
| --- | --- | ---: | --- |
| Deep Teal | Snow | 4.70:1 | Pass |
| Slate | Snow | 5.51:1 | Pass |
| Midnight | Snow | 15.04:1 | Pass |
| Ocean Teal | Midnight | 5.18:1 | Pass |
| Soft Teal | Midnight | 9.46:1 | Pass |
| Snow | Deep Slate | 12.27:1 | Pass |
| Amber | Midnight | 8.91:1 | Pass |
| Midnight | Ocean Teal | 5.18:1 | Pass |
| `amber-800` | Snow | 5.05:1 | Pass |
| `amber-800` | Mist | 4.40:1 | Fail |
| Ocean Teal | Snow | 2.90:1 | Fail |
| Amber | Snow | 1.69:1 | Fail |

- On light backgrounds, use Deep Teal or another darker option for regular text instead of Ocean Teal.
- If you need amber text on a light background, choose a darker shade from the extended palette and check its contrast against that background.
- When using teal or amber as a background, check its contrast with the text color as well.
- Check translucency, hover states, borders, and focus indicators against their actual backgrounds.

The table checks individual color pairs. It does not guarantee accessibility compliance for a website or application.

## 7. Design tokens for implementation

This example defines the extended palette as CSS custom properties. It does not require a particular technology stack or CSS framework. Use the same token names and values if you need a different format.

```css
:root {
  /* Teal */
  --color-teal-50: #F0FAFA;
  --color-teal-100: #D6F2F1;
  --color-teal-200: #AFE5E3;
  --color-teal-300: #7FD6D2;
  --color-teal-400: #45BDBB;
  --color-teal-500: #1FA3A3;
  --color-teal-600: #198E8E;
  --color-teal-700: #167C7C;
  --color-teal-800: #115C5E;
  --color-teal-900: #0B3C3F;
  --color-teal-950: #072629;

  /* Amber */
  --color-amber-50: #FFFAED;
  --color-amber-100: #FFF0CC;
  --color-amber-200: #FCE2A3;
  --color-amber-300: #F8D27B;
  --color-amber-400: #F5C563;
  --color-amber-500: #F2B84B;
  --color-amber-600: #D99C32;
  --color-amber-700: #B77D1E;
  --color-amber-800: #936014;
  --color-amber-900: #68430E;
  --color-amber-950: #3F2708;

  /* Neutral */
  --color-neutral-50: #F5F9F9;
  --color-neutral-100: #E1EBEB;
  --color-neutral-200: #CDDADA;
  --color-neutral-300: #B1C3C4;
  --color-neutral-400: #8DA5A7;
  --color-neutral-500: #6D8587;
  --color-neutral-600: #52696B;
  --color-neutral-700: #3A5052;
  --color-neutral-800: #223437;
  --color-neutral-900: #172426;
  --color-neutral-950: #0C1517;

  /* Core brand aliases */
  --brand-primary: var(--color-teal-500);
  --brand-accent: var(--color-amber-500);
  --brand-deep-teal: var(--color-teal-700);
  --brand-soft-teal: var(--color-teal-300);
  --brand-snow: var(--color-neutral-50);
  --brand-mist: var(--color-neutral-100);
  --brand-slate: var(--color-neutral-600);
  --brand-deep-slate: var(--color-neutral-800);
  --brand-midnight: var(--color-neutral-900);
}
```

These are primitive brand tokens and their aliases. Define separate semantic UI tokens for roles such as buttons, errors, and inputs.

## 8. Usage rules

Designers, developers, and AI coding agents should follow the same guidelines when creating branded materials:

- Make Ocean Teal central to the brand.
- Reserve Amber for brand marks or information that deserves special emphasis.
- Rely on Teal Neutral and use stronger colors sparingly.
- Start with the core palette and use the extended palette when needed.
- Consider both light and dark modes.
- Prioritize legibility over using a brand color.
- Keep brand colors separate from functional colors.
- Document any additions or changes to the brand palette here.

## 9. Out of scope

The following items are designed separately. The software's default theme does not have to use the brand palette directly.

| Item | Direction |
| --- | --- |
| Logo and icon shapes | Not decided. |
| Typography | Not decided. |
| Default shell UI | Design separately. |
| Prompt | Design separately. A compact, single-line prompt is one option. |
| Completion UI, input prediction, and syntax highlighting | Design separately. |
| Functional colors used by the shell | Design separately. |
| ANSI 16-color palette and terminal color theme | Design separately. Consider an optional official theme. |
| External command output colors | External commands normally control their own colors; don't recolor them to fit the brand. |

Distinguish between output controlled by the shell and themes controlled by the terminal emulator. Do not override an existing user theme with brand colors.

## 10. Version history

### v1.0

- Adopted Teal & Amber, Minimal, and Teal Neutral.
- Defined nine core colors and the 33-color extended scale that includes them.
- Adopted Solid × Soft Contrast as the visual direction.
- Kept brand colors separate from functional shell colors and the default theme.

The extended scale retains the adopted hex values. Its steps have not been equalized for perceived lightness using a space such as OKLCH, and not every color combination has been tested for accessibility. When adjusting the scale, consider compatibility with the existing core palette and branded materials, and document what changed.
