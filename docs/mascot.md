# Mo, the EdgeForager scout

<img src="../src/assets/mo-solo.png" width="280" alt="Mo pointing to a golden spark inside a closed glass cube">
<img src="../src/assets/mo.png" width="280" alt="Mo and four fellow scouts studying a spark inside a glass cube">

[Watch the 30 fps preview](mo-preview.mp4), [open the looping GIF](mo-preview.gif) or run `./edgeforager dashboard` to follow your own scans.

- **Searching.** Mo looks around during a live scan.
- **Working together.** Five scouts share a spark during multi-agent studies or overlapping scans. The group represents collaboration, regardless of worker count.
- **Found a lead.** Mo jumps once for a new, validated live `REVIEW` card. Base DEX leads also need a confirmed second quote. A spark means the evidence merits a closer look.

The dashboard checks local activity while the tab is visible. It respects reduced motion. Enable JavaScript for dashboard controls and automatic updates. The terminal view is available through `./edgeforager dashboard --terminal`.

## Artwork

The [solo illustration](../src/assets/mo-solo.png) and [team illustration](../src/assets/mo.png) show the same room through a sealed glass lid. Its 18° tilt takes inspiration from [Paul Rand’s NeXT design](https://www.paulrand.design/work/NeXT-Computers.html).

The dashboard uses the landing page illustration while idle and the [animated SVG](../src/assets/mo.svg) during activity. As Mo turns, [the animation](../src/assets/mo.js) narrows the eye farther from the viewer and points both pupils at the same target. The five scouts have their own poses and move independently.

<details>
<summary>Solo illustration prompt for built-in ImageGen</summary>

The reference was the five-scout illustration.

```text
Create the gorgeous single-scout version of the supplied five-scout icon. Keep this exact image's high-end soft 3D rendered art direction, camera and glass cube. Inside retain ONLY the white floating genie on the LEFT who is pointing toward the spark, now as the hero. Remove the other four genies and their shadows. Scale this one character up to about TWICE its current linear size so it fills the middle of the space, fully beneath the glass, floating at center slightly left, complete from curled top to curled tail, head diameter about 36% of overall canvas width. Recompose the single glowing four-point golden spark to the right of its pointing fingertip, INSIDE the cube. The character is Mo, exactly the same design as the reference. Keep the generous round pearl-white head, soft lavender underside, cute single curled wisp, a tapered curled floating tail instead of legs, one small softly folded hand and one dainty pointing arm. Gentle three-quarter view, turned just enough towards us to clearly see BOTH eyes. Take great care with the eyes. Two large perfectly smooth white oval eye shapes, delicate dark plum keylines with a sliver of clear space between them on the round face, two tiny perfectly round dark pupils with a glint looking naturally together at the same spark to the right. Warm amber light wraps onto the cheek, eye edges and hand. A tiny delighted open smile with pink tongue, clearly below the eyes. No glasses or bridge, no large irises, no eyebrows, no nose.
Keep cube exactly as reference, broad square glass lid tilting up toward right, transparent left and lower side walls, polished glowing mint-green bevelled edges, miniature deep indigo-violet space and sparse pinpricks of starlight within. Overhead view, physically plausible soft dimensional shading, contact shadows and reflections, soft shadow of Mo cast onto inner floor, translucent reflections on sealed lid over the scene. Nothing breaks the silhouette. Elegant, clean, beautifully lit 3D icon at small size. No props, planet, additional characters, text or ground. Transparent background outside the cube. Center the whole cube in square with the same clear margins as reference, no cropping.
```
</details>

<details>
<summary>Built-in ImageGen illustration prompt, updated with Mo’s name</summary>

The input was the earlier tilted cube illustration with five scouts. The dashboard animation was drawn separately in SVG and CSS.

```text
Use the reference as the design of our five original genies and the orientation of the sealed cube. Redraw with convincing THREE-DIMENSIONAL DEPTH as if looking down through glass into a real miniature diorama. The problem with the reference is that it looks like five flat stickers on the top. The NEW scene must be a true overhead bird's eye composition. Camera 65 degrees above the ground, looking DOWN THROUGH the closed glass ceiling from above, at the TOPS OF THE SCOUTS’ HEADS. See a generous depth of room beneath the transparent roof, with an inset indigo square floor, transparent receding inner walls, visible rear edges down inside, soft little projected shadows and blue atmospheric depth. Maintain the mint-edged cube suspended at an angle with the broad square TOP tilted 18 degrees counterclockwise as in reference, its left and lower side walls clearly transparent, outside silhouette isolated on transparent background.
EXACTLY FIVE individual scouts float at different heights INSIDE the room in a loose, asymmetric circle around ONE glowing amber four-point spark in midair. They are looking inward and down at their shared discovery, not posing or gazing out at the viewer. The spark casts a warm light onto the nearby cheeks. Make the perspective count! Nearest to us downstage, one large foreshortened white scout seen from ABOVE and BEHIND, mostly its round crown, one little signature curled wisp and tiny arms, with most of its body and tail concealed directly beneath its own head. Two medium genies on either side seen from above in inward facing three-quarter profile with partly visible eyes, different poses, one pointing to the spark. Two smaller more distant scouts deeper inside toward the back facing the spark, their faces readable, both foreheads and crowns visible above their eyes, their tiny tails curling below. Five heads total, at clearly different depths and sizes. Keep each silhouette distinct. These creatures are volumetric rounded white floating genies with purple undersides, one single delicate curled antenna each, big simple white outlined googly eyes with tiny ink pupils, and tiny bendy arms. Maintain the charm of this specific character, no ears, no legs, no clothes. Soft dimensional cel shading, luminous mint reflections on thick clear glass, sparse pinprick stardust inside, deep violet occlusion shadows, clean fine navy ink outlines, simple geometry, high-end illustrated game icon, charming and readable at small size. A faint diagonal reflection on the glass roof over the occupants. No characters outside the sealed glass. No flat rows, no text, no grids, no numbers, no logos, no furniture, no shadow outside the cube. Single large cube centered, clear margin outside every corner, square transparent PNG.
```
</details>
