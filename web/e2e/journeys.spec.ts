// The household's journeys through mise in a real browser, on the demo recipes (fixtures/demo-bundle), from an
// empty install: first-run setup, cooking at any serving count, an old dish address, writing a recipe, making the
// household's own version of a dish, printing a recipe card, answering the review queue, planning a week, shopping
// (offline too), a bad connection, importing a recipe from a link and from a file, a kitchen screen, phone layout,
// accessibility and signing out. They run in order and share one browser session, as a person would.
//
// The browser is in New York on a Sunday evening, when the date by UTC is already Monday. The app plans and shops
// the week by the viewer's own calendar, while the server, asked for no week, answers for its own by UTC. So in
// these journeys the browser's week is always the one before the server's, and anything that leans on the server's
// default week, in the app or in a journey, reads the wrong week on every run, not just for a few hours a week.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type BrowserContext, type Locator, type Page } from "@playwright/test";
import { fileURLToPath } from "node:url";

test.describe.configure({ mode: "serial" });

let context: BrowserContext;
let page: Page;

/** Where the browser is: west of Greenwich, so its Sunday evening is UTC's Monday. */
const ZONE = "America/New_York";
const DAY = 24 * 60 * 60 * 1000;

/** 02:39 UTC on the Monday of the server's current week: 9:39 or 10:39 on Sunday evening in New York. */
const sundayEvening = () => {
  const now = new Date();
  const monday = Date.UTC(
    now.getUTCFullYear(),
    now.getUTCMonth(),
    now.getUTCDate() - ((now.getUTCDay() + 6) % 7),
  );
  return new Date(monday + (2 * 60 + 39) * 60_000);
};
/** The time on the browser's clock, for every page of the session. */
let clock: Date;

test.beforeAll(async ({ browser }) => {
  context = await browser.newContext({ timezoneId: ZONE });
  clock = sundayEvening();
  // The date stands still while timers run as usual, so the day can't turn mid-run.
  await context.clock.setFixedTime(clock);
  page = await context.newPage();
});

test.afterAll(async () => {
  await context.close();
});

/** The amount shown next to an ingredient on a dish page. */
const amountOf = (name: string) =>
  page
    .getByRole("region", { name: "Ingredients" })
    .getByRole("listitem")
    .filter({ hasText: name })
    .locator(".amount");

/** Every ingredient in a list with its amount, as a person reads them: `{ "Spaghetti": "6 oz", … }`. */
const amountsIn = (list: Locator) =>
  list
    .getByRole("listitem")
    .evaluateAll((items) =>
      Object.fromEntries(
        items.map((i) => [
          i.querySelector(".name")?.firstChild?.textContent,
          i.querySelector(".amount")?.textContent,
        ]),
      ),
    );

/** How many pages a PDF has, counted from its page objects (Chromium writes them uncompressed). */
const pagesIn = (pdf: Buffer) => pdf.toString("latin1").match(/\/Type\s*\/Page(?!s)/g)?.length ?? 0;

/** A row on the shopping list, found by the food's name. */
const shoppingItem = (name: string): Locator =>
  page.locator(".shop-section li").filter({ has: page.locator(".item-name", { hasText: name }) });

/** The week the shopping page is showing, read from its link to that week's plan: "2026-11-09". */
const weekShown = async () => {
  const href = await page.locator('main a[href^="/plan?week="]').first().getAttribute("href");
  const week = href?.split("week=")[1] ?? "";
  expect(week, "the shopping page links to its week's plan").toMatch(/^\d{4}-\d{2}-\d{2}$/);
  return week;
};

/** The server's shopping list for the week on screen, as whoever is signed in. It names the week: asked for none,
 * the server answers for its own, by UTC, which on a Sunday evening here is next week. */
const listOnServer = async () => {
  const week = await weekShown();
  return (await context.request.get("/api/v1/shopping", { params: { week } })).json();
};

test("the first visit creates the admin account", async () => {
  await page.goto("/");
  await expect(page).toHaveURL(/\/setup$/);
  await expect(page.getByRole("heading", { name: "Welcome to mise" })).toBeVisible();
  await page.getByLabel("Your name").fill("Robin");
  await page.getByLabel("Username").fill("robin");
  await page.getByLabel("Password", { exact: false }).first().fill("a long enough password");
  await page.getByLabel("Password again").fill("a long enough password");
  await page.getByRole("button", { name: "Create account" }).click();
  await expect(page).toHaveURL(/\/$/);
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
});

test("a dish reads as published, and scales to any serving count", async () => {
  await page.getByRole("searchbox", { name: "Search dishes" }).fill("tomato pasta");
  await page.getByRole("searchbox", { name: "Search dishes" }).press("Enter");
  await page.getByRole("link", { name: /Weeknight Tomato Pasta/ }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Weeknight Tomato Pasta");

  // 2 servings is published: amounts exactly as written, pinches as pinches.
  await expect(amountOf("Spaghetti")).toHaveText("6 oz");
  await expect(amountOf("Red Pepper Flakes")).toHaveText("1 pinch");
  await expect(amountOf("Yellow Onion")).toHaveText("1 onion");

  // 3 isn't published: scaled, rounded up, and marked.
  await page.getByRole("button", { name: "More servings" }).click();
  await expect(page.getByText("3 servings isn't a published size")).toBeVisible();
  await expect(amountOf("Spaghetti")).toHaveText("≈9 oz");
  await expect(amountOf("Garlic")).toHaveText("≈3 cloves");
  // Steps with amounts are rewritten and say so (the accessibility scan below opens this page for these notes).
  await expect(page.getByText("Amounts scaled for this serving count.").first()).toBeVisible();

  // 4 is published again: exact, no marks.
  await page.getByRole("button", { name: "More servings" }).click();
  await expect(amountOf("Spaghetti")).toHaveText("12 oz");
  await expect(page.getByText("isn't a published size")).toHaveCount(0);

  // Back to 2, and onto this week's plan.
  await page.getByRole("region", { name: "Servings" }).getByRole("button", { name: "2" }).click();
  await page.getByRole("button", { name: "Add to plan" }).click();
  await expect(page.getByRole("button", { name: "Added" })).toBeDisabled();
});

test("the search's kinds each list what they say", async () => {
  await page.goto("/");
  const listed = await (await page.request.get("/api/v1/dishes")).json();
  const kinds = page.getByRole("radiogroup", { name: "What to show" });
  // The demo dishes are all recipes: "Everything" lists them all, as "Recipes" does.
  await kinds.getByRole("radio", { name: "Everything" }).click();
  await expect(kinds.getByRole("radio", { name: "Everything" })).toBeChecked();
  await expect(page.getByText(`${listed.total} dishes`)).toBeVisible();
  await kinds.getByRole("radio", { name: "Store items" }).click();
  await expect(page.getByText("0 dishes")).toBeVisible();
  await kinds.getByRole("radio", { name: "Recipes" }).click();
  await expect(page.getByText(`${listed.total} dishes`)).toBeVisible();
});

test("an old address for a renamed dish lands on its current one", async () => {
  // serve.mjs retires "tomato-pasta" for this dish, as grouping does when a dish is renamed.
  await page.goto("/dishes/tomato-pasta?s=4");
  await expect(page).toHaveURL(/\/dishes\/weeknight-tomato-pasta\?s=4$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Weeknight Tomato Pasta");
  await expect(amountOf("Spaghetti")).toHaveText("12 oz");
});

/** A photo to upload: 16 × 12 pixels of orange, as a PNG. */
const PHOTO = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAABAAAAAMCAIAAADkharWAAAAFUlEQVR42mO412NDEmIY1TCqATsCAAwgPJCWiDEFAAAAAElFTkSuQmCC",
  "base64",
);

/** How the editor reads the ingredient line that names `food`: its row under the ingredients box. */
const readingOf = (food: string) =>
  page
    .getByRole("region", { name: "How each ingredient reads" })
    .locator("ul.reading-list > li")
    .filter({ has: page.locator(".reading", { hasText: food }) });

test("a recipe is written from nothing, corrected, photographed, cooked at another size, and deleted", async () => {
  await page.goto("/");
  await page.getByRole("link", { name: "Write a recipe" }).click();
  await expect(page.getByRole("heading", { name: "Write a recipe" })).toBeVisible();
  await page.getByLabel("Title", { exact: true }).fill("Garlic Toast");
  await page.getByLabel("Servings").fill("2");
  await page
    .getByLabel("Ingredients")
    .fill("4 slices bread\n2 cloves garlic, minced\n2 TBSP hard cheese, grated\n1 TBSP olive oil");

  // Each line reads back as it will be stored, with the food it counts as.
  await expect(readingOf("garlic").locator(".reading")).toHaveText("2 cloves · garlic · minced");
  await expect(readingOf("garlic").locator(".food")).toHaveText("Garlic");
  await expect(readingOf("olive oil").locator(".food")).toHaveText("Olive Oil");
  // "hard cheese" is no food mise knows: the cook says it is Parmesan.
  await expect(readingOf("hard cheese").locator(".food")).toHaveText("new food");
  await page.getByRole("button", { name: "Change the food for hard cheese" }).click();
  await page.getByLabel("Find a food").fill("parm");
  await page.getByRole("button", { name: "Parmesan", exact: true }).click();
  await expect(readingOf("hard cheese").locator(".food")).toHaveText("Parmesan");

  await page
    .getByLabel("Steps")
    .fill(
      "Toast the bread.\nRub with the garlic, drizzle with 1 TBSP olive oil and top with the cheese.",
    );
  await page
    .getByLabel("Photo")
    .setInputFiles({ name: "toast.png", mimeType: "image/png", buffer: PHOTO });
  await expect(page.getByRole("img", { name: "The recipe's photo" })).toBeVisible();
  await page.getByRole("button", { name: "Save recipe" }).click();

  // Saved, it is a dish like any other, with its photo.
  await expect(page).toHaveURL(/\/dishes\/garlic-toast\?v=[0-9a-f-]+$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Garlic Toast");
  const hero = page.locator(".hero img");
  await expect(hero).toHaveAttribute("src", /\/api\/v1\/media\/[0-9a-f-]+\/1200$/);
  await expect
    .poll(() => hero.evaluate((img: HTMLImageElement) => img.naturalWidth))
    .toBeGreaterThan(0);
  await expect(amountOf("garlic")).toHaveText("2 cloves");
  await expect(amountOf("olive oil")).toHaveText("1 TBSP");

  // At another serving count the amounts follow, in the list and in the step that names one.
  await page.getByRole("button", { name: "More servings" }).click();
  await page.getByRole("button", { name: "More servings" }).click();
  await expect(amountOf("garlic")).toHaveText("≈4 cloves");
  await expect(amountOf("olive oil")).toHaveText("≈2 TBSP");
  await expect(page.getByText("drizzle with 2 TBSP olive oil")).toBeVisible();

  // Edited, it keeps the food the cook picked, and its dish follows the new title; the old address still lands.
  await page.getByRole("link", { name: "Edit recipe" }).click();
  await expect(page.getByRole("heading", { name: "Edit recipe" })).toBeVisible();
  await expect(page.getByLabel("Title", { exact: true })).toHaveValue("Garlic Toast");
  await expect(readingOf("hard cheese").locator(".food")).toHaveText("Parmesan");
  await page.getByLabel("Title", { exact: true }).fill("Garlic Cheese Toast");
  await page.getByRole("button", { name: "Save recipe" }).click();
  await expect(page).toHaveURL(/\/dishes\/garlic-cheese-toast\?v=[0-9a-f-]+$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Garlic Cheese Toast");
  await page.goto("/dishes/garlic-toast");
  await expect(page).toHaveURL(/\/dishes\/garlic-cheese-toast$/);

  // Deleted, it is gone, and the journeys after this one start from the demo recipes alone.
  await page.getByRole("link", { name: "Edit recipe" }).click();
  page.once("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "Delete recipe" }).click();
  await expect(page).toHaveURL(/\/$/);
  await page.goto("/dishes/garlic-cheese-toast");
  await expect(page.getByText("No such dish.")).toBeVisible();
});

test("the household makes its own version of a dish, changes it, and keeps both", async () => {
  await page.goto("/dishes/weeknight-tomato-pasta");
  await expect(amountOf("Spaghetti")).toHaveText("6 oz");
  await page.getByRole("button", { name: "Make my own version" }).click();

  // The copy opens in the editor with its lines written out, ready to change.
  await expect(page.getByRole("heading", { name: "Edit recipe" })).toBeVisible();
  await expect(page.getByLabel("Title", { exact: true })).toHaveValue("Weeknight Tomato Pasta");
  const lines = page.getByLabel("Ingredients");
  await expect(lines).toHaveValue(/^6 oz Spaghetti\n1 can Crushed Tomatoes\n/);
  await lines.fill((await lines.inputValue()).replace("6 oz Spaghetti", "8 oz Spaghetti"));
  await expect(readingOf("Spaghetti").locator(".reading")).toHaveText("8 oz · Spaghetti");
  await page.getByRole("button", { name: "Save recipe" }).click();

  // Saved, the dish shows the household's version, naming the one it came from, and has both.
  await expect(page).toHaveURL(/\/dishes\/weeknight-tomato-pasta\?v=[0-9a-f-]+$/);
  await expect(amountOf("Spaghetti")).toHaveText("8 oz");
  await expect(page.getByText("Your own version of")).toBeVisible();
  await page.getByText("All 2 versions").click();
  const versions = page.locator(".history li");
  await expect(versions).toHaveCount(2);
  await expect(versions.filter({ hasText: "yours" })).toHaveCount(1);

  // The original is as it was.
  await versions.filter({ hasNotText: "yours" }).getByRole("button").click();
  await expect(amountOf("Spaghetti")).toHaveText("6 oz");
  await expect(page.getByText("Your own version of")).toBeHidden();
  await expect(page.getByRole("link", { name: "Edit recipe" })).toBeHidden();

  // Deleted, the copy is gone, and the journeys after this one start from the demo recipes alone.
  await versions.filter({ hasText: "yours" }).getByRole("button").click();
  await page.getByRole("link", { name: "Edit recipe" }).click();
  page.once("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "Delete recipe" }).click();
  await expect(page).toHaveURL(/\/$/);
  await page.goto("/dishes/weeknight-tomato-pasta");
  await expect(page.getByText(/All \d+ versions/)).toBeHidden();
  await expect(amountOf("Spaghetti")).toHaveText("6 oz");
});

test("a serving count the server refuses says why, on the dish page and its card", async () => {
  // The API takes more than 0 and at most 24 servings (or the largest published size, when that's more).
  const refused = "Servings must be more than 0 and at most 24.";
  await page.goto("/dishes/weeknight-tomato-pasta?s=500");
  await expect(page.getByText(refused)).toBeVisible();
  await expect(page.getByText("Can't reach the server")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Try again" })).toHaveCount(0);

  await page.goto("/dishes/weeknight-tomato-pasta/card?s=500");
  await expect(page.getByText(refused)).toBeVisible();
  await expect(page.getByText("Can't reach the server")).toHaveCount(0);
  await page.getByRole("link", { name: "Back to the dish" }).click();
  await expect(page).toHaveURL(/\/dishes\/weeknight-tomato-pasta$/);
  await expect(amountOf("Spaghetti")).toHaveText("6 oz");

  // A server error, such as a proxy's 502 while mise restarts, isn't a refusal: it reads as before, with Try again.
  // The service worker fetches recipe data itself, so the browser context, not the page, sees the request.
  await context.route("**/api/v1/variants/*", (r) =>
    r.fulfill({ status: 502, body: "Bad Gateway" }),
  );
  for (const path of [
    "/dishes/weeknight-tomato-pasta?s=5",
    "/dishes/weeknight-tomato-pasta/card?s=5",
  ]) {
    await page.goto(path);
    await expect(page.getByText("Can't reach the server"), path).toBeVisible();
    await expect(page.getByRole("button", { name: "Try again" }), path).toBeVisible();
  }
  await context.unroute("**/api/v1/variants/*");
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page.locator(".card-steps li").first()).toBeVisible();
});

test("a dish prints as a card with the amounts the dish page shows", async () => {
  for (const servings of [2, 6]) {
    await page.goto(`/dishes/weeknight-tomato-pasta?s=${servings}`);
    const dishList = page.getByRole("region", { name: "Ingredients" });
    await expect(dishList.locator(".amount").first()).not.toBeEmpty();
    const shown = await amountsIn(dishList);
    expect(Object.keys(shown)).toContain("Spaghetti");

    await page.getByRole("link", { name: "Print a recipe card" }).click();
    await expect(page).toHaveURL(/\/dishes\/weeknight-tomato-pasta\/card\?/);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Weeknight Tomato Pasta");
    await expect(page.locator(".card-facts")).toContainText(`${servings} servings`);
    const cardList = page.getByRole("region", { name: "Ingredients" });
    await expect(cardList.locator(".amount").first()).not.toBeEmpty();
    expect(await amountsIn(cardList), `at ${servings} servings`).toEqual(shown);
  }
  // 6 isn't published: the card marks what it scaled, as the dish page does.
  await expect(page.getByText("6 servings isn't a published size")).toBeVisible();
  await expect(amountOf("Spaghetti")).toHaveText("≈18 oz");

  await page.getByRole("link", { name: "Back to the dish" }).click();
  await expect(page.getByRole("link", { name: "Print a recipe card" })).toBeVisible();

  // A version chosen with the options prints, and coming back finds the options as they were.
  await page.goto("/dishes/black-bean-tacos");
  const cheddar = page.getByRole("radio", { name: /Cheddar/ });
  await cheddar.click();
  await expect(amountOf("Cheddar Cheese")).toBeVisible();
  await page.getByRole("link", { name: "Print a recipe card" }).click();
  await expect(page).toHaveURL(/\/dishes\/black-bean-tacos\/card\?version=v2&s=2$/);
  await expect(amountOf("Cheddar Cheese")).toBeVisible();
  await page.getByRole("link", { name: "Back to the dish" }).click();
  await expect(cheddar).toHaveAttribute("aria-checked", "true");

  // A card's old address moves to the current one too.
  await page.goto("/dishes/tomato-pasta/card?s=4");
  await expect(page).toHaveURL(/\/dishes\/weeknight-tomato-pasta\/card\?s=4$/);
  await expect(amountOf("Spaghetti")).toHaveText("12 oz");
});

test("every demo recipe's card prints on one page", async () => {
  const listed = await (await page.request.get("/api/v1/dishes")).json();
  const cards: string[] = [];
  for (const { slug } of listed.items as { slug: string }[]) {
    const dish = await (await page.request.get(`/api/v1/dishes/${slug}`)).json();
    for (const { id } of dish.variants as { id: string }[])
      cards.push(`/dishes/${slug}/card?v=${id}`);
  }
  expect(cards).toHaveLength(5);
  /** How many pages a card prints on, on Letter and A4, as the browser's print dialog would make them. */
  const printed = async (card: string) => {
    await page.goto(card);
    await expect(page.getByRole("heading", { name: "Steps" })).toBeVisible();
    const letter = pagesIn(await page.pdf({ format: "Letter", preferCSSPageSize: true }));
    const a4 = pagesIn(await page.pdf({ format: "A4", preferCSSPageSize: true }));
    return Math.max(letter, a4);
  };
  for (const card of cards) expect(await printed(card), card).toBe(1);

  // The demo recipes are short and have no photos. A recipe as long as nine in ten of the household's (17
  // ingredients, six steps, about 2,400 characters of steps), with a photo, still fits. The service worker fetches
  // recipe data itself, so the browser context, not the page, sees the request.
  let repeat = 1;
  await context.route("**/api/v1/variants/*", async (r) => {
    const v = await (await r.fetch()).json();
    const ingredients = [...v.ingredients, ...EXTRA_INGREDIENTS].slice(0, 17);
    const steps = Array.from({ length: repeat }, () => LONG_STEPS)
      .flat()
      .map((text, i) => ({ ...v.steps[0], position: i + 1, text }));
    const image = { id: v.id, large: "/icon.svg", small: "/icon.svg", original: "/icon.svg" };
    await r.fulfill({ json: { ...v, ingredients, steps, image } });
  });
  expect(await printed(cards[0])).toBe(1);
  const ingredients = page.getByRole("region", { name: "Ingredients" }).getByRole("listitem");
  await expect(ingredients).toHaveCount(17);
  // And one three times as long doesn't, so the count above can fail.
  repeat = 3;
  expect(await printed(cards[0])).toBeGreaterThan(1);
  await expect(page.locator(".card-steps li")).toHaveCount(18);
  await context.unroute("**/api/v1/variants/*");
});

test("an admin accepts a food match from the review queue", async () => {
  // serve.mjs asks whether "Black Pepper" is right as matched, as matching asks of a name that could mean two
  // foods, whether "Cheddar Cheese" and "Shredded Cheddar Cheese" are one food, and what a version that has
  // Cheddar in place of Monterey Jack says about the two.
  await page.goto("/account");
  await expect(page.getByText("3 waiting.")).toBeVisible();
  await page.getByRole("link", { name: "Review queue" }).click();
  await expect(page).toHaveURL(/\/review$/);
  const item = page
    .getByRole("listitem")
    .filter({ has: page.getByRole("heading", { name: "Black Pepper" }) });
  await expect(item).toContainText("Black Pepper is a food of its own.");
  await expect(item).toContainText("black pepper or bell pepper");

  // The open queue fits a phone and passes the accessibility scan.
  await page.setViewportSize({ width: 375, height: 812 });
  const [scroll, width] = await page.evaluate(() => [
    document.documentElement.scrollWidth,
    window.innerWidth,
  ]);
  expect(scroll, `the review page is ${scroll}px wide on a ${width}px screen`).toBeLessThanOrEqual(
    width,
  );
  await page.setViewportSize({ width: 1280, height: 800 });
  const { violations } = await new AxeBuilder({ page }).analyze();
  const serious = violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target.join(" ")}: ${n.failureSummary}`));
  expect(serious).toEqual([]);

  await item.getByRole("button", { name: "Accept" }).click();
  await expect(item).toBeHidden();

  // The near-duplicate pair: merging folds the second spelling into the first, and the queue empties.
  const pair = page
    .getByRole("listitem")
    .filter({ has: page.getByRole("heading", { name: "Cheddar Cheese", exact: true }) });
  await expect(pair).toContainText("Cheddar Cheese and Shredded Cheddar Cheese are one food.");
  await pair.getByRole("button", { name: "One food" }).click();
  await expect(pair).toBeHidden();

  // The food swap, listed with the dish whose version makes it: either cheese can stand in for the other.
  const swap = page.getByRole("listitem").filter({
    has: page.getByRole("heading", { name: "Cheddar Cheese for Monterey Jack Cheese" }),
  });
  await expect(swap).toContainText("Cheddar Cheese can stand in for Monterey Jack Cheese.");
  await expect(swap.getByRole("link", { name: "Black Bean Tacos" })).toHaveAttribute(
    "href",
    "/dishes/black-bean-tacos",
  );
  await expect(swap).toContainText("with Cheddar Cheese instead of Monterey Jack Cheese");
  await swap.getByRole("button", { name: "Substitute" }).click();

  await expect(page.getByText("Nothing to review.")).toBeVisible();
  const queue = await (await page.request.get("/api/v1/review-items")).json();
  expect(queue.items).toEqual([]);
  // The second spelling is gone: one food covers both names now.
  const foods = await (await page.request.get("/api/v1/foods?q=cheddar")).json();
  expect(foods.items.map((f: { name: string }) => f.name)).not.toContain("Shredded Cheddar Cheese");
});

/** Lines to lengthen a demo recipe's ingredients to a long recipe's. */
const EXTRA_INGREDIENTS = [
  "Fresh Basil",
  "Green Beans",
  "Lemon",
  "Butter",
  "Panko Breadcrumbs",
  "Chicken Stock Concentrate",
  "Sour Cream",
  "Scallions",
  "Black Pepper",
  "Honey",
  "Soy Sauce",
  "Rice Vinegar",
].map((name) => ({ name, amount: "1½ TBSP", allergens: [], scaled: false, shipped: true }));

/** Six steps as long as a long recipe's, written for this test. */
const LONG_STEPS = [
  "Bring a large pot of salted water to a boil. Peel and finely chop the onion. Peel and mince the garlic. Trim the green beans and cut them into bite-size pieces. Zest the lemon, then cut it into wedges. Pick the basil leaves from their stems and tear any large ones. Thinly slice the scallions, keeping the white and green parts apart. Grate the cheese into a small bowl and set it aside for the end.",
  "In a small bowl, stir together the honey, soy sauce, rice vinegar and a splash of water until the honey dissolves. In another bowl, mix the breadcrumbs with half the lemon zest, a pinch of salt and a drizzle of oil. Heat a large pan over medium-high heat and toast the crumbs, stirring often, until golden, 3 to 4 minutes. Move them to a plate to cool, so they stay crisp, and wipe out the pan with a paper towel.",
  "Once the water boils, add the pasta and cook until just tender, 9 to 11 minutes. Add the green beans for the last 3 minutes so they cook through but keep some bite. Before draining, scoop out a cup of the cooking water and keep it nearby. Drain the pasta and beans together in a colander, give them a shake, and return them to the empty pot off the heat. Toss with a little oil so the pasta doesn't stick while you finish the sauce.",
  "While the pasta cooks, heat a drizzle of oil in the same pan over medium heat. Add the onion and the white parts of the scallions, season with salt and pepper, and cook, stirring now and then, until soft and lightly browned, 5 to 6 minutes. Add the garlic and cook until fragrant, about 30 seconds more, taking care that it doesn't burn or turn bitter. Turn the heat down if the onion starts to catch on the bottom.",
  "Stir the crushed tomatoes, stock concentrate and the honey mixture into the pan. Bring to a simmer, then lower the heat and cook, stirring occasionally, until the sauce thickens slightly, 4 to 5 minutes. Stir in the butter until melted. Taste and season with salt and pepper. If the sauce gets too thick before the pasta is ready, loosen it with a splash of the reserved cooking water.",
  "Add the sauce to the pot with the pasta and beans and toss over low heat until everything is coated, adding more cooking water a little at a time until glossy. Stir in the sour cream, the remaining lemon zest and half the cheese. Divide between bowls and top with the toasted crumbs, the rest of the cheese, the basil and the green scallions. Serve with the lemon wedges on the side.",
];

test("two more dishes and the week's list take under 20 interactions", async () => {
  // The Phase 3 gate: from a plan with one dish to the full list, counting every click and keystroke burst.
  let interactions = 0;
  const act = async (step: () => Promise<unknown>) => {
    interactions++;
    await step();
  };
  await act(() =>
    page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Plan" }).click(),
  );
  for (const dish of ["Black Bean Tacos", "Lemon Herb Chicken"]) {
    await act(() =>
      page.getByRole("searchbox", { name: "Search your dishes" }).fill(dish.split(" ")[0]),
    );
    await act(() => page.getByRole("button", { name: `Add ${dish}` }).click());
    await expect(page.locator(".plan-list").getByText(dish)).toBeVisible();
  }
  await act(() => page.getByRole("link", { name: "Shopping list" }).click());
  await expect(page.getByRole("heading", { name: "Produce" })).toBeVisible();
  expect(interactions).toBeLessThan(20);

  // One line per food, added up exactly across the three recipes at 2 servings each.
  await expect(shoppingItem("Garlic").locator(".item-amount")).toHaveText("3 cloves"); // 2 + 1
  await expect(shoppingItem("Yellow Onion").locator(".item-amount")).toHaveText("1½ onions"); // 1 + ½
  await expect(shoppingItem("Black Beans").locator(".item-amount")).toHaveText("1 can");
  // Pantry lines are listed to check, not to buy: 1 TBSP + 1 TBSP + 1 tsp of oil.
  const check = page.locator(".shop-section").filter({
    has: page.getByRole("heading", { name: "Check you have" }),
  });
  await expect(check.locator("li").filter({ hasText: "Olive Oil" })).toContainText("2⅓ TBSP");
  // Store sections in the order a shop is walked.
  const sections = await page.locator(".shop-section h2").allTextContents();
  expect(sections.indexOf("Produce")).toBeLessThan(sections.indexOf("Dairy & Eggs"));
  expect(sections.at(-1)).toBe("Check you have");
});

test("on a Sunday evening west of Greenwich, the week planned is the household's own", async () => {
  // The clock these journeys run on: Sunday here, Monday already by UTC.
  const days = await page.evaluate(() => [new Date().getDay(), new Date().getUTCDay()]);
  expect(days).toEqual([0, 1]);
  // Sunday ends the week that began six days ago, and that is the week on screen.
  await expect(page.getByRole("heading", { name: "This week", exact: true })).toBeVisible();
  const week = await weekShown();
  expect(week).toBe(new Date(clock.getTime() - 7 * DAY).toISOString().slice(0, 10));

  // The three dishes are on that week's plan. The server's own week, the one it answers for when asked for none,
  // is a later one by UTC, and nothing landed there.
  const planned = await (await page.request.get("/api/v1/plan", { params: { week } })).json();
  expect(planned.week).toBe(week);
  expect(planned.entries.map((e: { title: string }) => e.title)).toEqual([
    "Weeknight Tomato Pasta",
    "Black Bean Tacos",
    "Lemon Herb Chicken",
  ]);
  const servers = await (await page.request.get("/api/v1/plan")).json();
  expect(servers.week > week, `the server's week, ${servers.week}, is after ${week}`).toBe(true);
  expect(servers.entries).toEqual([]);
  const serversList = await (await page.request.get("/api/v1/shopping")).json();
  expect(serversList.sections).toEqual([]);
});

test("kinds of one food share a line, and its tick survives a reload", async () => {
  // The pasta asks for a yellow onion and the tacos for half a cup of any onion: one line, in onions.
  const onions = page.locator(".shop-section li").filter({ hasText: /onion/i });
  await expect(onions).toHaveCount(1);
  await expect(onions.locator(".item-name")).toContainText("Yellow Onion");
  await expect(onions.locator(".item-amount")).toHaveText("1½ onions");
  await onions.getByRole("checkbox").check();
  await expect(onions.getByRole("checkbox")).toBeChecked();
  // Wait for the server to have the tick, so the reload reads it from there, not from the device's queue.
  await expect
    .poll(async () => {
      const list = await listOnServer();
      const items = list.sections.flatMap(
        (s: { items: { name: string; checked: boolean }[] }) => s.items,
      );
      return items.find((i: { name: string }) => i.name === "Yellow Onion")?.checked;
    })
    .toBe(true);

  await page.reload();
  const reloaded = page.locator(".shop-section li").filter({ hasText: /onion/i });
  await expect(reloaded).toHaveCount(1);
  await expect(reloaded.getByRole("checkbox")).toBeChecked();
});

test("ticks survive a reload, and the list keeps working offline", async () => {
  const garlic = shoppingItem("Garlic").getByRole("checkbox");
  await garlic.check();
  await page.reload();
  await expect(shoppingItem("Garlic").getByRole("checkbox")).toBeChecked();

  // The service worker keeps the app itself, so it can open with no connection at all.
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  if (!(await page.evaluate(() => !!navigator.serviceWorker.controller))) await page.reload();
  expect(await page.evaluate(() => !!navigator.serviceWorker.controller)).toBe(true);

  await context.setOffline(true);
  await shoppingItem("Spaghetti").getByRole("checkbox").check();
  await page.getByRole("textbox", { name: "Add something else" }).fill("Foil");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("status")).toContainText("Offline");
  await expect(page.getByText("not sent yet")).toBeVisible();

  // Reopening with no signal: the app loads from the service worker, the list from the phone's copy, and the
  // waiting changes are still on it.
  await page.reload();
  await expect(page.getByText("Offline: showing what this device has saved.")).toBeVisible();
  await expect(shoppingItem("Spaghetti").getByRole("checkbox")).toBeChecked();
  await expect(page.locator(".shop-section li").filter({ hasText: "Foil" })).toBeVisible();

  // Back online, the waiting changes are sent, once each.
  await context.setOffline(false);
  await expect(page.getByText("not sent yet")).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByRole("status")).toHaveCount(0);
  const list = await listOnServer();
  const items = list.sections.flatMap(
    (s: { items: { name: string; checked: boolean }[] }) => s.items,
  );
  expect(items.find((i: { name: string }) => i.name === "Spaghetti").checked).toBe(true);
  expect(items.find((i: { name: string }) => i.name === "Garlic").checked).toBe(true);
  expect(list.extras.map((x: { name: string }) => x.name)).toEqual(["Foil"]);
});

test("an addition whose answer is lost is sent again and added once", async () => {
  // The server saves the first send, but the answer never reaches the phone, so the addition stays waiting.
  let sends = 0;
  let firstSaved = () => {};
  const savedOnce = new Promise<void>((resolve) => (firstSaved = resolve));
  await page.route("**/api/v1/shopping/extras", async (r) => {
    sends++;
    if (sends > 1) return r.continue();
    await r.fetch();
    firstSaved();
    await r.abort();
  });
  await page.getByRole("textbox", { name: "Add something else" }).fill("Tape");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  // "not sent yet" shows from the moment the addition is queued, so it can't tell us the server has it: wait for
  // the first send to have been saved before reading the server's list.
  await savedOnce;
  await expect(page.getByText("not sent yet")).toBeVisible();
  const saved = await listOnServer();
  expect(saved.extras.map((x: { name: string }) => x.name)).toEqual(["Foil", "Tape"]);

  // Reopening sends it again, and the server knows it already.
  await page.reload();
  await expect.poll(() => sends, { timeout: 15_000 }).toBe(2);
  await expect(page.getByText("not sent yet")).toHaveCount(0);
  await expect(page.getByRole("checkbox", { name: "Tape", exact: true })).toHaveCount(1);
  const list = await listOnServer();
  expect(list.extras.map((x: { name: string }) => x.name)).toEqual(["Foil", "Tape"]);
  await page.unroute("**/api/v1/shopping/extras");
});

test("a list left open in one tab keeps saving after another tab signs in", async () => {
  await page.goto("/shopping");
  await expect(shoppingItem("Black Beans")).toBeVisible();
  // Another tab signs in again (as after a session that expired), which starts a new sign-in on this device.
  const other = await context.newPage();
  await other.goto("/account");
  await other.evaluate(() => localStorage.setItem("mise:sign-in", `other-tab-${Date.now()}`));
  await other.close();
  // The first tab, still open, ticks something offline; it must survive a reload.
  await context.setOffline(true);
  await shoppingItem("Black Beans").getByRole("checkbox").check();
  await expect(page.getByRole("status")).toContainText("Offline");
  await page.reload();
  await expect(shoppingItem("Black Beans").getByRole("checkbox")).toBeChecked();
  await context.setOffline(false);
  await expect(page.getByRole("status")).toHaveCount(0, { timeout: 15_000 });
});

test("a stalled network answers from the copy kept on the device within a few seconds", async () => {
  // A dish read with a signal is kept for offline use.
  await page.goto("/dishes/weeknight-tomato-pasta");
  await expect(amountOf("Spaghetti")).toHaveText("6 oz");
  // Then the signal goes weak: recipe requests are sent and never answered, as on a train or in a basement.
  const stalled: { abort: () => Promise<void> }[] = [];
  const stall = (r: { abort: () => Promise<void> }) => void stalled.push(r);
  await context.route("**/api/v1/dishes/**", stall);
  await context.route("**/api/v1/variants/**", stall);
  const asked = Date.now();
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Weeknight Tomato Pasta", {
    timeout: 6_000,
  });
  await expect(amountOf("Spaghetti")).toHaveText("6 oz");
  expect(Date.now() - asked, "the copy shows within a few seconds").toBeLessThan(6_000);
  expect(
    stalled.length,
    "the recipe was asked for, and the network never answered",
  ).toBeGreaterThan(0);
  await context.unroute("**/api/v1/dishes/**");
  await context.unroute("**/api/v1/variants/**");
  await Promise.all(stalled.map((r) => r.abort().catch(() => {})));
});

/** How many servings of a dish the server has on this week's plan, the week the browser calls this one. */
const servingsOnServer = (title: string) => async () => {
  const week = new Date(clock.getTime() - 7 * DAY).toISOString().slice(0, 10);
  const plan = await (await page.request.get("/api/v1/plan", { params: { week } })).json();
  return plan.entries.find((e: { title: string }) => e.title === title)?.servings;
};

test("quick taps on a planned dish's + and − land on the count tapped to", async () => {
  await page.goto("/plan");
  const tacos = page.locator(".plan-list li").filter({ hasText: "Black Bean Tacos" });
  await expect(tacos.locator("output")).toHaveText("2");
  // Each change takes a while to answer, so every tap lands before the first answer does.
  await page.route("**/api/v1/plan/entries/*", async (r) => {
    await new Promise((resolve) => setTimeout(resolve, 300));
    await r.continue();
  });
  const more = page.getByRole("button", { name: "More servings of Black Bean Tacos" });
  for (let i = 0; i < 3; i++) await more.click();
  await expect(tacos.locator("output")).toHaveText("5");
  await expect.poll(servingsOnServer("Black Bean Tacos")).toBe(5);
  await expect(tacos.locator("output")).toHaveText("5");

  const fewer = page.getByRole("button", { name: "Fewer servings of Black Bean Tacos" });
  for (let i = 0; i < 3; i++) await fewer.click();
  await expect(tacos.locator("output")).toHaveText("2");
  await expect.poll(servingsOnServer("Black Bean Tacos")).toBe(2);
  await page.unroute("**/api/v1/plan/entries/*");
  await page.reload();
  await expect(tacos.locator("output")).toHaveText("2");
});

test("a change with no signal says what failed, and its button still works", async () => {
  // On the plan: the count goes back to what the server has, and the buttons still take taps.
  await page.route("**/api/v1/plan/entries/*", (r) => r.abort());
  const tacos = page.locator(".plan-list li").filter({ hasText: "Black Bean Tacos" });
  await page.getByRole("button", { name: "More servings of Black Bean Tacos" }).click();
  await expect(page.locator(".notice")).toHaveText("Can't reach the server, so that wasn't saved.");
  await expect(tacos.locator("output")).toHaveText("2");
  await page.getByRole("button", { name: "Remove Black Bean Tacos" }).click();
  await expect(page.locator(".notice")).toHaveText("Can't reach the server, so that wasn't saved.");
  await expect(tacos).toBeVisible();
  await expect(
    page.getByRole("button", { name: "More servings of Black Bean Tacos" }),
  ).toBeEnabled();
  await page.unroute("**/api/v1/plan/entries/*");

  // On a dish: adding it to the plan, and making the household's own version.
  await page.goto("/dishes/weeknight-tomato-pasta");
  await page.route("**/api/v1/plan/entries", (r) => r.abort());
  const add = page.getByRole("button", { name: "Add to plan" });
  await add.click();
  await expect(page.getByRole("region", { name: "Add to plan" }).locator(".form-error")).toHaveText(
    "Can't reach the server, so it wasn't added to the plan.",
  );
  await expect(add).toBeEnabled();
  await page.unroute("**/api/v1/plan/entries");
  await page.route("**/api/v1/variants/*/fork", (r) => r.abort());
  const own = page.getByRole("button", { name: "Make my own version" });
  await own.click();
  await expect(page.getByText("Can't reach the server, so nothing was copied.")).toBeVisible();
  await expect(own).toBeEnabled();
  await page.unroute("**/api/v1/variants/*/fork");

  // On the account page: a new API token, and a new password.
  await page.goto("/account");
  await page.route("**/api/v1/me/**", (r) => r.abort());
  const tokens = page.locator("section").filter({
    has: page.getByRole("heading", { name: "API tokens" }),
  });
  await tokens.getByLabel("Name").fill("Grocy sync");
  await tokens.getByRole("button", { name: "Create token" }).click();
  await expect(tokens.locator(".form-error")).toHaveText(
    "Can't reach the server, so no token was made.",
  );
  await expect(tokens.getByRole("button", { name: "Create token" })).toBeEnabled();
  const password = page.locator("section").filter({
    has: page.getByRole("heading", { name: "Change password" }),
  });
  await password.getByLabel("Current password").fill("a long enough password");
  await password.getByLabel("New password").fill("another long password");
  await password.getByLabel("Again").fill("another long password");
  await password.getByRole("button", { name: "Save" }).click();
  await expect(password.locator(".form-error")).toHaveText(
    "Can't reach the server, so the password wasn't changed.",
  );

  // The errors read in the dark as well as in the light.
  for (const colorScheme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme });
    const { violations } = await new AxeBuilder({ page }).withRules(["color-contrast"]).analyze();
    const unreadable = violations.flatMap((v) => v.nodes.map((n) => n.target.join(" ")));
    expect(unreadable, `${colorScheme} mode`).toEqual([]);
  }
  await page.unroute("**/api/v1/me/**");
});

test("a page that fails to draw shows the error page, with a way on", async () => {
  // An answer the app can't read: a dish with none of a dish's parts.
  await context.route("**/api/v1/dishes/a-broken-answer", (r) =>
    r.fulfill({ json: { slug: "a-broken-answer" } }),
  );
  await page.goto("/dishes/a-broken-answer");
  await expect(page.getByRole("alert")).toContainText("Something went wrong");
  await expect(page.getByText("This page couldn't be shown. Reload to try again.")).toBeVisible();
  // The top bar is still there, and leads on.
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Plan" }).click();
  await expect(page.locator(".plan-list")).toBeVisible();
  await context.unroute("**/api/v1/dishes/a-broken-answer");
});

test("a kitchen screen steps through the week's first dish and times a step", async ({
  browser,
}) => {
  // Robin, an admin, adds a kitchen screen on the account page and gets its one-time link.
  await page.goto("/account");
  const devices = page.locator("section").filter({
    has: page.getByRole("heading", { name: "Kitchen devices" }),
  });
  await devices.getByLabel("Name").fill("Kitchen Echo");
  await devices.getByRole("button", { name: "Add device" }).click();
  const link = await devices.locator("code").textContent();
  expect(link).toContain("/api/v1/auth/kitchen?code=");

  // The screen in the kitchen: 1280 × 800, a browser of its own in the same place and at the same time as Robin's,
  // so its week is the one Robin planned, on a clock the journey can move on.
  const kitchen = await browser.newContext({
    viewport: { width: 1280, height: 800 },
    timezoneId: ZONE,
  });
  await kitchen.clock.install({ time: clock });
  const screen = await kitchen.newPage();
  await screen.goto(link!);
  await expect(screen).toHaveURL(/\/kitchen$/);
  await expect(screen.getByRole("heading", { name: "This week", exact: true })).toBeVisible();
  await expect(screen.getByRole("navigation", { name: "Main" })).toHaveCount(0);

  // This week's first planned dish, at the 2 servings planned: everything it takes, then the steps.
  const first = screen.locator(".kitchen-dishes li").first();
  await expect(first).toContainText("Weeknight Tomato Pasta");
  await expect(first).toContainText("2 servings");
  await first.getByRole("link").click();
  await expect(screen.getByRole("heading", { level: 1 })).toHaveText("Weeknight Tomato Pasta");
  const all = screen.getByRole("region", { name: "Ingredients" });
  expect(await amountsIn(all)).toMatchObject({ Spaghetti: "6 oz", "Yellow Onion": "1 onion" });
  await screen.getByRole("button", { name: "Start cooking" }).click();
  await expect(screen.getByText("Step 1 of 5")).toBeVisible();

  // A swipe to the left moves on a step; the step shows what it uses, with its amounts.
  const text = await screen.locator(".kitchen-text").boundingBox();
  const [x, y] = [text!.x + text!.width / 2, text!.y + text!.height / 2];
  await screen.mouse.move(x, y);
  await screen.mouse.down();
  await screen.mouse.move(x - 240, y, { steps: 6 });
  await screen.mouse.up();
  await expect(screen.getByText("Step 2 of 5")).toBeVisible();
  expect(await amountsIn(screen.getByRole("region", { name: "In this step" }))).toEqual({
    Garlic: "2 cloves",
    "Yellow Onion": "1 onion",
    "Red Pepper Flakes": "1 pinch",
    "Olive Oil": "1 TBSP",
  });

  // "5-6 minutes" in the step starts a timer at the range's lower end, and it counts down.
  await screen.getByRole("button", { name: "Start a timer for 5-6 minutes" }).click();
  const timer = screen.getByRole("region", { name: "Timers" }).getByRole("listitem");
  await expect(timer).toContainText("Step 2: 5-6 minutes");
  await expect(timer.getByRole("timer")).toHaveText("5:00");
  await screen.clock.runFor(3000);
  await expect(timer.getByRole("timer")).toHaveText("4:57");

  // It keeps counting on the next step (the arrow keys move too), and the view has no serious accessibility
  // problems, timer and all.
  await screen.keyboard.press("ArrowRight");
  await expect(screen.getByText("Step 3 of 5")).toBeVisible();
  await expect(timer.getByRole("timer")).toHaveText("4:57");
  const { violations } = await new AxeBuilder({ page: screen }).analyze();
  const serious = violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target.join(" ")}: ${n.failureSummary}`));
  expect(serious).toEqual([]);

  // At five minutes it rings, says to check and how long the step allows, and stops when told.
  await screen.clock.runFor(5 * 60_000);
  await expect(screen.getByRole("alert")).toHaveText(
    "5 minutes are up. Check it: the step allows up to 1 minute more.",
  );
  await timer.getByRole("button", { name: "Stop Step 2: 5-6 minutes" }).click();
  await expect(screen.getByRole("region", { name: "Timers" })).toHaveCount(0);

  // On to the last step, and done goes back to the week.
  await screen.getByRole("button", { name: "Next" }).click();
  await screen.getByRole("button", { name: "Next" }).click();
  await expect(screen.getByText("Step 5 of 5")).toBeVisible();
  await screen.getByRole("button", { name: "Done" }).click();
  await expect(screen).toHaveURL(/\/kitchen$/);

  // The step view fits a phone too, and a kitchen screen opens nothing but kitchen mode.
  await screen.setViewportSize({ width: 375, height: 812 });
  await first.getByRole("link").click();
  await screen.getByRole("button", { name: "Start cooking" }).click();
  await expect(screen.getByText("Step 1 of 5")).toBeVisible();
  const [scroll, width] = await screen.evaluate(() => [
    document.documentElement.scrollWidth,
    window.innerWidth,
  ]);
  expect(scroll).toBeLessThanOrEqual(width);
  await screen.goto("/shopping");
  await expect(screen).toHaveURL(/\/kitchen$/);
  await kitchen.close();
});

test("work queued as one person never lands on whoever signs in after them", async () => {
  // Robin, the admin, adds Sam, in a household of Sam's own.
  const made = await page.request.post("/api/v1/users", {
    data: { username: "sam", password: "sam's long password", household_name: "Sam's household" },
  });
  expect(made.ok()).toBe(true);
  await page.goto("/shopping");
  await expect(shoppingItem("Black Beans")).toBeVisible();
  // Opening the list sends anything still waiting and loads it again; a load answering after the addition below
  // would rightly send it, as Robin, before Sam signs in.
  await page.waitForLoadState("networkidle");

  // Robin adds something the server can't take just now, so it waits on the device.
  await page.route("**/api/v1/shopping/extras", (r) => r.abort());
  await page.getByRole("textbox", { name: "Add something else" }).fill("Robin's foil");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByText("not sent yet")).toBeVisible();
  await page.unroute("**/api/v1/shopping/extras");

  // Sam signs in, in another tab: the cookie is shared, so every tab now talks to the server as Sam.
  const other = await context.newPage();
  await other.request.post("/api/v1/auth/logout");
  const login = await other.request.post("/api/v1/auth/login", {
    data: { username: "sam", password: "sam's long password" },
  });
  expect(login.ok()).toBe(true);
  await other.goto("/plan");
  await expect(other.getByText("Nothing planned yet")).toBeVisible();

  // Robin's tab notices the new sign-in and tries again, with its waiting work made as Robin: the server refuses
  // it as meant for someone else, and the tab follows Sam instead of sending it as Sam.
  await expect(page.getByText("Nothing planned for this week yet")).toBeVisible();
  await page.waitForLoadState("networkidle");
  // Robin's addition named this week, so this week's list is where it would have landed.
  const sams = await listOnServer();
  expect(sams.extras).toEqual([]);
  // Robin's addition is still waiting on the device, for Robin.
  const waiting = await page.evaluate(() =>
    Object.keys(localStorage)
      .filter((k) => k.endsWith(":pending"))
      .map((k) => localStorage.getItem(k))
      .join(""),
  );
  expect(waiting).toContain("Robin's foil");
  await other.close();
});

test("what one household read never shows to the next one signed in on this tab", async () => {
  // The last journey left Sam signed in. Robin signs back in, writes a recipe only Robin's household sees, and
  // searches for it here.
  const robins = await context.newPage();
  await robins.request.post("/api/v1/auth/logout");
  const robin = await robins.request.post("/api/v1/auth/login", {
    data: { username: "robin", password: "a long enough password" },
  });
  expect(robin.ok()).toBe(true);
  await robins.close();
  const written = await page.request.post("/api/v1/recipes", {
    data: {
      title: "Robin's Secret Soup",
      servings: 2,
      ingredients: [{ text: "2 leeks, sliced" }],
      steps: ["Simmer the leeks."],
    },
  });
  expect(written.ok()).toBe(true);
  await page.goto("/?q=Secret+Soup");
  const soup = page.getByRole("link", { name: /Robin's Secret Soup/ });
  await expect(soup).toBeVisible();
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Shopping" })
    .click();
  await expect(shoppingItem("Black Beans")).toBeVisible();

  // Sam, of another household, signs in in another tab, without anyone signing out here.
  const sams = await context.newPage();
  await sams.request.post("/api/v1/auth/logout");
  const sam = await sams.request.post("/api/v1/auth/login", {
    data: { username: "sam", password: "sam's long password" },
  });
  expect(sam.ok()).toBe(true);
  await sams.close();

  // This tab moves on to the plan; the server says the account changed, and the app follows Sam.
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Plan" }).click();
  await expect(page.getByText("Nothing planned yet")).toBeVisible();

  // Back to Robin's search with the network gone: nothing Robin read comes back, from the app's memory or from the
  // recipes the service worker keeps for offline use.
  await context.setOffline(true);
  await page.goBack();
  await page.goBack();
  await expect(page).toHaveURL(/q=Secret/);
  await expect(page.getByText("Couldn't reach the server.")).toBeVisible();
  await expect(soup).toHaveCount(0);
  await context.setOffline(false);

  // Sam's own list holds nothing of Robin's household.
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Shopping" })
    .click();
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  await page.waitForLoadState("networkidle");
  await expect(shoppingItem("Black Beans")).toHaveCount(0);
});

const pages = [
  "/",
  "/dishes/weeknight-tomato-pasta",
  // Scaled: the "Amounts scaled" and "Check amounts" step notes show.
  "/dishes/weeknight-tomato-pasta?s=3",
  "/dishes/weeknight-tomato-pasta/card?s=6",
  "/recipes/new",
  "/plan",
  "/shopping",
  "/account",
  "/import",
];

test("a recipe imported from a link opens as a dish of the household's own", async () => {
  await page.goto("/");
  await page.getByRole("link", { name: "Import recipes" }).click();
  await expect(page).toHaveURL(/\/import$/);
  const link = page.getByLabel("Link to a recipe page");
  // A page with no recipe says so. (Refused addresses are API tests: this server allows private ones.)
  await link.fill("http://127.0.0.1:8096/web-pages/no-recipe.html");
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("no recipe found");

  await link.fill("http://127.0.0.1:8096/web-pages/no-image.html");
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(page).toHaveURL(/\/dishes\/five-minute-hummus\?v=/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Five-Minute Hummus");
  await expect(amountOf("tahini")).toHaveText("3 TBSP");

  // The same page again changes nothing: it says so, and the dish is the one already there.
  await page.goto("/import");
  await page
    .getByLabel("Link to a recipe page")
    .fill("http://127.0.0.1:8096/web-pages/no-image.html");
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(page).toHaveURL(/\/dishes\/five-minute-hummus\?v=/);
  const found = await (await page.request.get("/api/v1/dishes?q=hummus")).json();
  expect(found.total).toBe(1);
});

test("a recipe imported from a file opens as a dish of the household's own", async () => {
  await page.goto("/import");
  // A file that isn't a recipe says so.
  const file = page.getByLabel("Export file");
  await file.setInputFiles({
    name: "package.json",
    mimeType: "application/json",
    buffer: Buffer.from('{"name": "left-pad"}'),
  });
  await page.getByRole("button", { name: "Import file" }).click();
  await expect(page.getByRole("alert")).toContainText("holds no recipe mise reads");

  // A recipe saved as schema.org JSON, from the fixtures written for mise.
  await file.setInputFiles(
    fileURLToPath(
      new URL("../../fixtures/import-files/schema-org/miso-glazed-squash.json", import.meta.url),
    ),
  );
  await page.getByRole("button", { name: "Import file" }).click();
  await expect(page).toHaveURL(/\/dishes\/miso-glazed-squash\?v=/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Miso-Glazed Squash");
  await expect(amountOf("white miso")).toHaveText("2 TBSP");
});

test("every page fits a phone without sideways scrolling", async () => {
  await page.setViewportSize({ width: 375, height: 812 });
  for (const path of pages) {
    await page.goto(path);
    await expect(page.locator("main")).toBeVisible();
    const [scroll, width] = await page.evaluate(() => [
      document.documentElement.scrollWidth,
      window.innerWidth,
    ]);
    expect(scroll, `${path} is ${scroll}px wide on a ${width}px screen`).toBeLessThanOrEqual(width);
  }
  await page.setViewportSize({ width: 1280, height: 800 });
});

test("pages have no serious accessibility problems", async () => {
  for (const path of pages) {
    await page.goto(path);
    // Scan the page as it rests: loaded, and not dimmed while a new version or serving count loads.
    await page.waitForLoadState("networkidle");
    await expect(page.locator(".stale")).toHaveCount(0);
    for (const colorScheme of ["light", "dark"] as const) {
      await page.emulateMedia({ colorScheme });
      const { violations } = await new AxeBuilder({ page }).analyze();
      const serious = violations
        .filter((v) => v.impact === "serious" || v.impact === "critical")
        .flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target.join(" ")}: ${n.failureSummary}`));
      expect(serious, `${path} in ${colorScheme} mode`).toEqual([]);
    }
    await page.emulateMedia({ colorScheme: "light" });
  }
});

/** The API answers the service worker holds for offline use: recipes and photos, by address. */
const keptAnswers = () =>
  page.evaluate(async () => {
    const kept: string[] = [];
    for (const name of await caches.keys()) {
      const requests = await (await caches.open(name)).keys();
      kept.push(
        ...requests.map((r) => new URL(r.url).pathname).filter((p) => p.startsWith("/api")),
      );
    }
    return kept;
  });

test("signing out leaves nothing of the household on the device", async () => {
  // The journeys so far left recipes kept for offline use.
  await page.goto("/");
  await expect.poll(keptAnswers).not.toEqual([]);
  await page.goto("/account");
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page).toHaveURL(/\/login/);
  const kept = await page.evaluate(() =>
    Object.keys(localStorage).filter((k) => k.startsWith("mise:")),
  );
  expect(kept).toEqual([]);
  // Nor the recipes and photos kept for offline use: they are the household's, and the next person to sign in
  // here may be of another.
  await expect.poll(keptAnswers).toEqual([]);
});

test("signing in with no signal says so, and signs in once the signal is back", async () => {
  await page.route("**/api/v1/auth/login", (r) => r.abort());
  await page.getByLabel("Username").fill("robin");
  await page.getByLabel("Password").fill("a long enough password");
  const signIn = page.getByRole("button", { name: "Sign in" });
  await signIn.click();
  await expect(page.getByRole("alert")).toHaveText(
    "Can't reach the server, so you're not signed in yet.",
  );
  await expect(signIn).toBeEnabled();
  await page.unroute("**/api/v1/auth/login");
  await signIn.click();
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
});
