import { useState } from "react"
import {
  Music2,
  Minus,
  Plus,
  SunMoon,
  Folder,
  Check,
  RotateCcw,
} from "lucide-react"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
import { Input } from "@/components/ui/input"
import { Tabs, TabsList, TabsTrigger, TabsContent } from "@/components/ui/tabs"
import {
  Card,
  CardHeader,
  CardTitle,
  CardDescription,
  CardContent,
} from "@/components/ui/card"
import { Switch } from "@/components/ui/switch"
import { useTheme } from "@/components/theme-provider"

const parts = Object.keys(import.meta.glob("./components/ui/*.tsx"))
  .map((path) => path.split("/").pop()!.replace(".tsx", ""))
  .sort()
const samples = ["Foundation kick.wav", "Brush seven.wav", "Backbeat 01.wav"]
export default function App() {
  const { theme, setTheme } = useTheme()
  const [query, search] = useState(""),
    [sample, select] = useState(samples[0]),
    [gain, setGain] = useState(0),
    [muted, mute] = useState(false),
    [filter, setFilter] = useState(""),
    [applied, apply] = useState(false)
  return (
    <main className="mx-auto flex max-w-5xl flex-col gap-6 p-5 sm:p-8">
      <header className="flex items-center justify-between gap-3">
        <div>
          <div className="mb-2 flex items-center gap-2">
            <Music2 className="size-5" />
            <h1 className="text-xl font-semibold">fframes UI lab</h1>
          </div>
          <p className="text-sm text-muted-foreground">
            Rhea · Inter · Neutral · Base UI
          </p>
        </div>
        <Button
          variant="outline"
          size="icon"
          aria-label="Toggle theme"
          onClick={() => setTheme(theme === "dark" ? "light" : "dark")}
        >
          <SunMoon />
        </Button>
      </header>
      <Tabs defaultValue="studio">
        <TabsList>
          <TabsTrigger value="studio">Studio controls</TabsTrigger>
          <TabsTrigger value="components">Component inventory</TabsTrigger>
        </TabsList>
        <TabsContent
          value="studio"
          className="mt-5 grid items-start gap-4 md:grid-cols-2"
        >
          <Card>
            <CardHeader>
              <CardTitle>Project media</CardTitle>
              <CardDescription>Choose a sample to inspect.</CardDescription>
            </CardHeader>
            <CardContent className="grid gap-3">
              <Input
                aria-label="Search samples"
                placeholder="Search samples…"
                value={query}
                onChange={(e) => search(e.target.value)}
              />
              <div className="grid gap-1">
                {samples
                  .filter((n) => n.toLowerCase().includes(query.toLowerCase()))
                  .map((n) => (
                    <Button
                      key={n}
                      className="justify-start"
                      variant={n === sample ? "secondary" : "ghost"}
                      aria-pressed={n === sample}
                      onClick={() => select(n)}
                    >
                      <Music2 />
                      {n}
                      {n === sample && <Check className="ml-auto" />}
                    </Button>
                  ))}
                {!samples.some((n) =>
                  n.toLowerCase().includes(query.toLowerCase())
                ) && (
                  <p className="text-sm text-muted-foreground">
                    No matching samples.
                  </p>
                )}
              </div>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>Region inspector</CardTitle>
              <CardDescription>{sample}</CardDescription>
            </CardHeader>
            <CardContent className="grid gap-4 text-sm">
              <div className="flex items-center justify-between">
                Gain
                <div className="flex items-center gap-2">
                  <Button
                    variant="outline"
                    size="icon-sm"
                    aria-label="Lower gain"
                    onClick={() => setGain(gain - 1)}
                  >
                    <Minus />
                  </Button>
                  <output className="min-w-12 text-center tabular-nums">
                    {gain} dB
                  </output>
                  <Button
                    variant="outline"
                    size="icon-sm"
                    aria-label="Raise gain"
                    onClick={() => setGain(gain + 1)}
                  >
                    <Plus />
                  </Button>
                </div>
              </div>
              <label className="flex items-center justify-between">
                Mute
                <Switch checked={muted} onCheckedChange={mute} />
              </label>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>Agent plan</CardTitle>
              <CardDescription>
                Place the selected hit at the start of the cycle.
              </CardDescription>
            </CardHeader>
            <CardContent className="flex items-center gap-3">
              <Button
                variant="outline"
                size="sm"
                onClick={() => apply(!applied)}
              >
                {applied ? (
                  <>
                    <RotateCcw />
                    Undo
                  </>
                ) : (
                  "Implement"
                )}
              </Button>
              <Badge variant="secondary">{applied ? "Applied" : "Ready"}</Badge>
            </CardContent>
          </Card>
        </TabsContent>
        <TabsContent value="components" className="mt-5 grid gap-4">
          <p className="text-sm text-muted-foreground">
            {parts.length} local component modules for mockups.
          </p>
          <Input
            aria-label="Filter components"
            placeholder="Filter components…"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          <div className="flex flex-wrap gap-2">
            {parts
              .filter((p) => p.includes(filter.toLowerCase()))
              .map((p) => (
                <Badge key={p} variant="outline">
                  <Folder />
                  {p}
                </Badge>
              ))}
          </div>
        </TabsContent>
      </Tabs>
      <footer className="text-xs text-muted-foreground">
        Mock data only. Controls do not change a song.
      </footer>
    </main>
  )
}
