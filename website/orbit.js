// The project in the Impro window of this page. It is a real one: `node src/main.js` prints what the
// window's terminal prints. `files` are as on disk, `head` holds what Git has of the changed ones
// (null for a new file), `commits` is the history with every change in it. The people are made up.
"use strict";
const ORBIT = {
 "files": {
  ".gitignore": "node_modules/\n",
  ".impro/Notes/Ideas.md": "# Ideas\n\n- Compare Jupiter with Saturn, see [[Orbit plan]]\n- Show how fast each moon moves\n\n#plan\n",
  ".impro/Notes/Moons.md": "# Moons\n\nThe four large ones, by distance. The numbers are in [[moons.js]].\n\n- **Io**: volcanoes, and the shortest year\n- **Europa**: an ocean under the ice\n- **Ganymede**: the largest moon there is\n- **Callisto**: old craters, far out\n\nTheir periods follow from the [[Third law]]. #jupiter\n",
  ".impro/Notes/Orbit plan.md": "# Orbit plan\n\n- [x] List the [[Moons]]\n- [x] Work out the period, see [[Third law]]\n- [x] Print a table\n- [ ] Add the moons of Saturn\n- [ ] Draw the orbits to scale\n\n| Version | What it does |\n| --- | --- |\n| 0.1 | periods in days |\n| 0.2 | a table |\n| 0.3 | any planet |\n\n#plan\n",
  ".impro/Notes/Third law.md": "# Third law\n\nThe square of the period grows with the cube of the distance:\n\n```js\n2 * Math.PI * Math.sqrt(distance ** 3 / JUPITER)\n```\n\nUsed in [[kepler.js]], for the [[Moons]]. #jupiter #physics\n",
  "README.md": "# Orbit\n\nHow long do the large moons of Jupiter take for one orbit?\nThe distance alone is enough to tell.\n\n```sh\nnpm start\n```\n\n| Moon | Period |\n| --- | --- |\n| Io | 1.77 days |\n| Europa | 3.55 days |\n| Ganymede | 7.16 days |\n| Callisto | 16.69 days |\n\nThe units are in [units.md](docs/units.md), the plan is in [[Orbit plan]].\n",
  "docs/units.md": "# Units\n\n| Value | Unit |\n| --- | --- |\n| Distance | km, from the centre of Jupiter |\n| Period | days of 86,400 seconds |\n\nThe formula is in [kepler.js](../src/kepler.js).\n",
  "package.json": "{\n    \"name\": \"orbit\",\n    \"version\": \"0.1.0\",\n    \"type\": \"module\",\n    \"scripts\": {\n        \"start\": \"node src/main.js\",\n        \"test\": \"node test/periods.js\"\n    }\n}\n",
  "src/kepler.js": "// Kepler's third law, for anything that circles Jupiter.\n\n/** Jupiter's gravitational parameter, in km³/s². */\nconst JUPITER = 126686534;\nconst SECONDS_PER_DAY = 86400;\n\n/** The days one orbit takes, at a distance in km. */\nexport function periodDays(distance) {\n    const seconds = 2 * Math.PI * Math.sqrt(distance ** 3 / JUPITER);\n    return seconds / SECONDS_PER_DAY;\n}\n",
  "src/main.js": "import { periodDays } from \"./kepler.js\";\nimport { moons } from \"./moons.js\";\nimport { header, row } from \"./table.js\";\n\nheader();\nfor (const moon of moons) {\n    row(moon, periodDays(moon.distance));\n}\n",
  "src/moons.js": "// The four large moons, which Galileo saw in January 1610.\n// Distances are in km, from the centre of Jupiter.\nexport const moons = [\n    { name: \"Io\", distance: 421800 },\n    { name: \"Europa\", distance: 671100 },\n    { name: \"Ganymede\", distance: 1070400 },\n    { name: \"Callisto\", distance: 1882700 },\n];\n",
  "src/saturn.js": "// Moons of Saturn, for version 0.3.\nexport const titan = { name: \"Titan\", distance: 1221870 };\n",
  "src/table.js": "// A plain table for the terminal.\n\nexport function header() {\n    line(\"moon\", \"distance\", \"period\");\n}\n\nexport function row(moon, days) {\n    const distance = moon.distance.toLocaleString(\"en\");\n    line(moon.name, distance + \" km\", days.toFixed(2) + \" d\");\n}\n\nfunction line(name, distance, period) {\n    console.log(name.padEnd(10) + distance.padStart(13) + period.padStart(10));\n}\n",
  "test/periods.js": "import { periodDays } from \"../src/kepler.js\";\n\nfunction check(what, passed) {\n    console.log((passed ? \"ok    \" : \"FAIL  \") + what);\n}\n\ncheck(\"Io needs 1.77 days\", periodDays(421800).toFixed(2) === \"1.77\");\ncheck(\"far moons need longer\", periodDays(1882700) > periodDays(421800));\n"
 },
 "head": {
  "src/moons.js": "// The four moons Galileo saw in January 1610.\n// Distances are in km, from the centre of Jupiter.\nexport const moons = [\n    { name: \"Io\", distance: 421800 },\n    { name: \"Europa\", distance: 671100 },\n    { name: \"Ganymede\", distance: 1070400 },\n    { name: \"Callisto\", distance: 1882700 },\n];\n",
  "src/saturn.js": null
 },
 "commits": [
  {
   "id": "a20dbb9",
   "parents": [],
   "who": "Mira Solberg",
   "ago": 200,
   "subject": "Start the project",
   "branch": "main",
   "col": 0,
   "files": [
    [
     ".gitignore",
     "new",
     "@@ -0,0 +1 @@\n+node_modules/"
    ],
    [
     "README.md",
     "new",
     "@@ -0,0 +1,3 @@\n+# Orbit\n+\n+How long do the large moons of Jupiter take for one orbit?"
    ],
    [
     "package.json",
     "new",
     "@@ -0,0 +1,9 @@\n+{\n+    \"name\": \"orbit\",\n+    \"version\": \"0.1.0\",\n+    \"type\": \"module\",\n+    \"scripts\": {\n+        \"start\": \"node src/main.js\",\n+        \"test\": \"node test/periods.js\"\n+    }\n+}"
    ],
    [
     "src/main.js",
     "new",
     "@@ -0,0 +1 @@\n+console.log(\"Io, Europa, Ganymede, Callisto\");"
    ],
    [
     "test/periods.js",
     "new",
     "@@ -0,0 +1 @@\n+console.log(\"nothing to test yet\");"
    ]
   ]
  },
  {
   "id": "10694db",
   "parents": [
    "a20dbb9"
   ],
   "who": "Mira Solberg",
   "ago": 180,
   "subject": "List the moons with their distances",
   "branch": "main",
   "col": 1,
   "files": [
    [
     "src/main.js",
     "mod",
     "@@ -1 +1,5 @@\n-console.log(\"Io, Europa, Ganymede, Callisto\");\n+import { moons } from \"./moons.js\";\n+\n+for (const moon of moons) {\n+    console.log(moon.name, moon.distance);\n+}"
    ],
    [
     "src/moons.js",
     "new",
     "@@ -0,0 +1,8 @@\n+// The four moons Galileo saw in January 1610.\n+// Distances are in km, from the centre of Jupiter.\n+export const moons = [\n+    { name: \"Io\", distance: 421800 },\n+    { name: \"Europa\", distance: 671100 },\n+    { name: \"Ganymede\", distance: 1070400 },\n+    { name: \"Callisto\", distance: 1882700 },\n+];"
    ]
   ]
  },
  {
   "id": "2a125ab",
   "parents": [
    "10694db"
   ],
   "who": "Jon Aker",
   "ago": 150,
   "subject": "Work out the period with Kepler's third law",
   "branch": "kepler",
   "col": 2,
   "files": [
    [
     "src/kepler.js",
     "new",
     "@@ -0,0 +1,9 @@\n+// Kepler's third law, for anything that circles Jupiter.\n+\n+/** Jupiter's gravitational parameter, in km³/s². */\n+const JUPITER = 126686534;\n+\n+/** The time for one orbit, in seconds. */\n+export function period(distance) {\n+    return 2 * Math.PI * Math.sqrt(distance ** 3 / JUPITER);\n+}"
    ],
    [
     "src/main.js",
     "mod",
     "@@ -1,5 +1,6 @@\n+import { period } from \"./kepler.js\";\n import { moons } from \"./moons.js\";\n \n for (const moon of moons) {\n-    console.log(moon.name, moon.distance);\n+    console.log(moon.name, period(moon.distance));\n }"
    ]
   ]
  },
  {
   "id": "9a80495",
   "parents": [
    "10694db"
   ],
   "who": "Mira Solberg",
   "ago": 140,
   "subject": "Say which units are used",
   "branch": "main",
   "col": 2,
   "files": [
    [
     "docs/units.md",
     "new",
     "@@ -0,0 +1,8 @@\n+# Units\n+\n+| Value | Unit |\n+| --- | --- |\n+| Distance | km, from the centre of Jupiter |\n+| Period | days of 86,400 seconds |\n+\n+The formula is in [kepler.js](../src/kepler.js)."
    ]
   ]
  },
  {
   "id": "4118186",
   "parents": [
    "2a125ab"
   ],
   "who": "Jon Aker",
   "ago": 130,
   "subject": "Give the period in days",
   "branch": "kepler",
   "col": 3,
   "files": [
    [
     "src/kepler.js",
     "mod",
     "@@ -2,8 +2,10 @@\n \n /** Jupiter's gravitational parameter, in km³/s². */\n const JUPITER = 126686534;\n+const SECONDS_PER_DAY = 86400;\n \n-/** The time for one orbit, in seconds. */\n-export function period(distance) {\n-    return 2 * Math.PI * Math.sqrt(distance ** 3 / JUPITER);\n+/** The days one orbit takes, at a distance in km. */\n+export function periodDays(distance) {\n+    const seconds = 2 * Math.PI * Math.sqrt(distance ** 3 / JUPITER);\n+    return seconds / SECONDS_PER_DAY;\n }"
    ],
    [
     "src/main.js",
     "mod",
     "@@ -1,6 +1,6 @@\n-import { period } from \"./kepler.js\";\n+import { periodDays } from \"./kepler.js\";\n import { moons } from \"./moons.js\";\n \n for (const moon of moons) {\n-    console.log(moon.name, period(moon.distance));\n+    console.log(moon.name, periodDays(moon.distance));\n }"
    ]
   ]
  },
  {
   "id": "a252dd0",
   "parents": [
    "9a80495",
    "4118186"
   ],
   "who": "Mira Solberg",
   "ago": 120,
   "subject": "Merge branch 'kepler'",
   "branch": "main",
   "col": 4,
   "files": [
    [
     "src/kepler.js",
     "new",
     "@@ -0,0 +1,11 @@\n+// Kepler's third law, for anything that circles Jupiter.\n+\n+/** Jupiter's gravitational parameter, in km³/s². */\n+const JUPITER = 126686534;\n+const SECONDS_PER_DAY = 86400;\n+\n+/** The days one orbit takes, at a distance in km. */\n+export function periodDays(distance) {\n+    const seconds = 2 * Math.PI * Math.sqrt(distance ** 3 / JUPITER);\n+    return seconds / SECONDS_PER_DAY;\n+}"
    ],
    [
     "src/main.js",
     "mod",
     "@@ -1,5 +1,6 @@\n+import { periodDays } from \"./kepler.js\";\n import { moons } from \"./moons.js\";\n \n for (const moon of moons) {\n-    console.log(moon.name, moon.distance);\n+    console.log(moon.name, periodDays(moon.distance));\n }"
    ],
    [
     "docs/units.md",
     "new",
     "@@ -0,0 +1,8 @@\n+# Units\n+\n+| Value | Unit |\n+| --- | --- |\n+| Distance | km, from the centre of Jupiter |\n+| Period | days of 86,400 seconds |\n+\n+The formula is in [kepler.js](../src/kepler.js)."
    ]
   ]
  },
  {
   "id": "9913cc9",
   "parents": [
    "a252dd0"
   ],
   "who": "Jon Aker",
   "ago": 96,
   "subject": "Print a table",
   "branch": "table",
   "col": 5,
   "files": [
    [
     "src/main.js",
     "mod",
     "@@ -1,6 +1,8 @@\n import { periodDays } from \"./kepler.js\";\n import { moons } from \"./moons.js\";\n+import { header, row } from \"./table.js\";\n \n+header();\n for (const moon of moons) {\n-    console.log(moon.name, periodDays(moon.distance));\n+    row(moon, periodDays(moon.distance));\n }"
    ],
    [
     "src/table.js",
     "new",
     "@@ -0,0 +1,14 @@\n+// A plain table for the terminal.\n+\n+export function header() {\n+    line(\"moon\", \"distance\", \"period\");\n+}\n+\n+export function row(moon, days) {\n+    const distance = moon.distance.toLocaleString(\"en\");\n+    line(moon.name, distance + \" km\", days.toFixed(2) + \" d\");\n+}\n+\n+function line(name, distance, period) {\n+    console.log(name.padEnd(10) + distance.padStart(13) + period.padStart(10));\n+}"
    ]
   ]
  },
  {
   "id": "8a0e678",
   "parents": [
    "a252dd0"
   ],
   "who": "Mira Solberg",
   "ago": 90,
   "subject": "Write down what the numbers mean",
   "branch": "main",
   "col": 5,
   "files": [
    [
     ".impro/Notes/Moons.md",
     "new",
     "@@ -0,0 +1,10 @@\n+# Moons\n+\n+The four large ones, by distance. The numbers are in [[moons.js]].\n+\n+- **Io**: volcanoes, and the shortest year\n+- **Europa**: an ocean under the ice\n+- **Ganymede**: the largest moon there is\n+- **Callisto**: old craters, far out\n+\n+Their periods follow from the [[Third law]]. #jupiter"
    ],
    [
     ".impro/Notes/Third law.md",
     "new",
     "@@ -0,0 +1,9 @@\n+# Third law\n+\n+The square of the period grows with the cube of the distance:\n+\n+```js\n+2 * Math.PI * Math.sqrt(distance ** 3 / JUPITER)\n+```\n+\n+Used in [[kepler.js]], for the [[Moons]]. #jupiter #physics"
    ]
   ]
  },
  {
   "id": "380faf6",
   "parents": [
    "8a0e678"
   ],
   "who": "Mira Solberg",
   "ago": 72,
   "subject": "Test the periods against known values",
   "branch": "main",
   "col": 6,
   "files": [
    [
     "test/periods.js",
     "mod",
     "@@ -1 +1,8 @@\n-console.log(\"nothing to test yet\");\n+import { periodDays } from \"../src/kepler.js\";\n+\n+function check(what, passed) {\n+    console.log((passed ? \"ok    \" : \"FAIL  \") + what);\n+}\n+\n+check(\"Io needs 1.77 days\", periodDays(421800).toFixed(2) === \"1.77\");\n+check(\"far moons need longer\", periodDays(1882700) > periodDays(421800));"
    ]
   ]
  },
  {
   "id": "41d49d5",
   "parents": [
    "380faf6",
    "9913cc9"
   ],
   "who": "Mira Solberg",
   "ago": 60,
   "subject": "Merge branch 'table'",
   "branch": "main",
   "col": 7,
   "files": [
    [
     "src/main.js",
     "mod",
     "@@ -1,6 +1,8 @@\n import { periodDays } from \"./kepler.js\";\n import { moons } from \"./moons.js\";\n+import { header, row } from \"./table.js\";\n \n+header();\n for (const moon of moons) {\n-    console.log(moon.name, periodDays(moon.distance));\n+    row(moon, periodDays(moon.distance));\n }"
    ],
    [
     "src/table.js",
     "new",
     "@@ -0,0 +1,14 @@\n+// A plain table for the terminal.\n+\n+export function header() {\n+    line(\"moon\", \"distance\", \"period\");\n+}\n+\n+export function row(moon, days) {\n+    const distance = moon.distance.toLocaleString(\"en\");\n+    line(moon.name, distance + \" km\", days.toFixed(2) + \" d\");\n+}\n+\n+function line(name, distance, period) {\n+    console.log(name.padEnd(10) + distance.padStart(13) + period.padStart(10));\n+}"
    ],
    [
     ".impro/Notes/Moons.md",
     "new",
     "@@ -0,0 +1,10 @@\n+# Moons\n+\n+The four large ones, by distance. The numbers are in [[moons.js]].\n+\n+- **Io**: volcanoes, and the shortest year\n+- **Europa**: an ocean under the ice\n+- **Ganymede**: the largest moon there is\n+- **Callisto**: old craters, far out\n+\n+Their periods follow from the [[Third law]]. #jupiter"
    ],
    [
     ".impro/Notes/Third law.md",
     "new",
     "@@ -0,0 +1,9 @@\n+# Third law\n+\n+The square of the period grows with the cube of the distance:\n+\n+```js\n+2 * Math.PI * Math.sqrt(distance ** 3 / JUPITER)\n+```\n+\n+Used in [[kepler.js]], for the [[Moons]]. #jupiter #physics"
    ],
    [
     "test/periods.js",
     "mod",
     "@@ -1 +1,8 @@\n-console.log(\"nothing to test yet\");\n+import { periodDays } from \"../src/kepler.js\";\n+\n+function check(what, passed) {\n+    console.log((passed ? \"ok    \" : \"FAIL  \") + what);\n+}\n+\n+check(\"Io needs 1.77 days\", periodDays(421800).toFixed(2) === \"1.77\");\n+check(\"far moons need longer\", periodDays(1882700) > periodDays(421800));"
    ]
   ]
  },
  {
   "id": "7cb77eb",
   "parents": [
    "41d49d5"
   ],
   "who": "Jon Aker",
   "ago": 48,
   "subject": "Plan the next versions",
   "branch": "notes",
   "col": 8,
   "files": [
    [
     ".impro/Notes/Ideas.md",
     "new",
     "@@ -0,0 +1,6 @@\n+# Ideas\n+\n+- Compare Jupiter with Saturn, see [[Orbit plan]]\n+- Show how fast each moon moves\n+\n+#plan"
    ],
    [
     ".impro/Notes/Orbit plan.md",
     "new",
     "@@ -0,0 +1,15 @@\n+# Orbit plan\n+\n+- [x] List the [[Moons]]\n+- [x] Work out the period, see [[Third law]]\n+- [x] Print a table\n+- [ ] Add the moons of Saturn\n+- [ ] Draw the orbits to scale\n+\n+| Version | What it does |\n+| --- | --- |\n+| 0.1 | periods in days |\n+| 0.2 | a table |\n+| 0.3 | any planet |\n+\n+#plan"
    ]
   ]
  },
  {
   "id": "adc7643",
   "parents": [
    "41d49d5"
   ],
   "who": "Mira Solberg",
   "ago": 40,
   "subject": "Show the result in the README",
   "branch": "main",
   "col": 8,
   "files": [
    [
     "README.md",
     "mod",
     "@@ -1,3 +1,17 @@\n # Orbit\n \n How long do the large moons of Jupiter take for one orbit?\n+The distance alone is enough to tell.\n+\n+```sh\n+npm start\n+```\n+\n+| Moon | Period |\n+| --- | --- |\n+| Io | 1.77 days |\n+| Europa | 3.55 days |\n+| Ganymede | 7.16 days |\n+| Callisto | 16.69 days |\n+\n+The units are in [units.md](docs/units.md), the plan is in [[Orbit plan]]."
    ]
   ]
  },
  {
   "id": "8ea8987",
   "parents": [
    "adc7643",
    "7cb77eb"
   ],
   "who": "Mira Solberg",
   "ago": 30,
   "subject": "Merge branch 'notes'",
   "branch": "main",
   "col": 9,
   "files": [
    [
     ".impro/Notes/Ideas.md",
     "new",
     "@@ -0,0 +1,6 @@\n+# Ideas\n+\n+- Compare Jupiter with Saturn, see [[Orbit plan]]\n+- Show how fast each moon moves\n+\n+#plan"
    ],
    [
     ".impro/Notes/Orbit plan.md",
     "new",
     "@@ -0,0 +1,15 @@\n+# Orbit plan\n+\n+- [x] List the [[Moons]]\n+- [x] Work out the period, see [[Third law]]\n+- [x] Print a table\n+- [ ] Add the moons of Saturn\n+- [ ] Draw the orbits to scale\n+\n+| Version | What it does |\n+| --- | --- |\n+| 0.1 | periods in days |\n+| 0.2 | a table |\n+| 0.3 | any planet |\n+\n+#plan"
    ],
    [
     "README.md",
     "mod",
     "@@ -1,3 +1,17 @@\n # Orbit\n \n How long do the large moons of Jupiter take for one orbit?\n+The distance alone is enough to tell.\n+\n+```sh\n+npm start\n+```\n+\n+| Moon | Period |\n+| --- | --- |\n+| Io | 1.77 days |\n+| Europa | 3.55 days |\n+| Ganymede | 7.16 days |\n+| Callisto | 16.69 days |\n+\n+The units are in [units.md](docs/units.md), the plan is in [[Orbit plan]]."
    ]
   ]
  },
  {
   "id": "c9b95af",
   "parents": [
    "8ea8987"
   ],
   "who": "Jon Aker",
   "ago": 8,
   "subject": "Set the version to 0.2.0",
   "branch": "any-planet",
   "col": 10,
   "files": [
    [
     "package.json",
     "mod",
     "@@ -1,6 +1,6 @@\n {\n     \"name\": \"orbit\",\n-    \"version\": \"0.1.0\",\n+    \"version\": \"0.2.0\",\n     \"type\": \"module\",\n     \"scripts\": {\n         \"start\": \"node src/main.js\","
    ]
   ]
  }
 ],
 "tags": {
  "a252dd0": "v0.1.0",
  "8ea8987": "v0.2.0"
 },
 "lanes": {
  "kepler": -1,
  "table": 1,
  "notes": -1,
  "any-planet": 1
 },
 "at": "8ea8987"
};
