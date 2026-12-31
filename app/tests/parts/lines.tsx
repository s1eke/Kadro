// Lines of subtitles in several languages, in an app that is set in fonts of its own.
import { mount, View } from "nsh";
import { CueText } from "../../src/player/Cues";
import { useFonts } from "../../src/ui/fonts";

const LINES = ["我们必须觉醒", "私たちは目を覚ます", "カメラ", "약속"];
const plain = { bold: false, italic: false, underline: false, color: null, scale: 1 };

mount(() => {
  useFonts();
  return (
    <View class="gap-2 p-4">
      <Each of={LINES}>{(text) => <CueText spans={[{ text: text(), ...plain }]} height={400} />}</Each>
    </View>
  );
});
