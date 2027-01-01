// What others made that is built into Kadro, and the licences it comes with.
import { List, resource, Text, View } from "nsh";
import { t } from "nsh/i18n";
// Written by tools/notices.py.
import NOTICES from "../../assets/NOTICES.txt?url";
import { CARD } from "../ui/group";
import { INSET, Middle, Page, Scrolls } from "../ui/page";
import { Failed, Waiting } from "../ui/state";

/** The parts that share a licence, by name and version, and its text. */
interface Notice {
  of: string;
  text: string;
}

async function read(): Promise<Notice[]> {
  const all = await (await fetch(NOTICES)).text();
  const [, ...parts] = all.split(/\n={78}\n/);
  return parts.map((part) => {
    const end = part.indexOf("\n\n");
    // The text says which licence it is.
    const names = part.slice(0, end).split("\n").map((line) => line.replace(/ \(.*\)$/, ""));
    return { of: names.join(", "), text: part.slice(end).trim() };
  });
}

export function NoticesPage() {
  const notices = resource(read);
  return (
    <Page title={t("settings.notices")} testID="notices">
      <If
        when={!notices.error()}
        else={
          <Middle>
            <Failed error={notices.error()} onRetry={() => notices.refetch()} />
          </Middle>
        }
      >
        <Scrolls>
          {(by) => (
            <List
              {...by()}
              contentClass={`${INSET} pb-12 pt-2`}
              each={notices() ?? []}
              keyExtractor={(_, index) => String(index)}
              estimatedItemSize={320}
              empty={<Waiting />}
            >
              {(notice) => (
                <View selectable class={`mb-4 w-full max-w-[640px] ${CARD}`}>
                  <Text class="px-4 py-3 text-label text-foreground">{notice().of}</Text>
                  <Text class="border-t border-line px-4 py-3 text-label text-muted-foreground">{notice().text}</Text>
                </View>
              )}
            </List>
          )}
        </Scrolls>
      </If>
    </Page>
  );
}
