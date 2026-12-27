// What `Tone::show` does, for every pixel of a film. In front of it stand the
// version of the language and what comes: EXTERNAL, PLANES (1 when it is red,
// green and blue already), HLG.
#ifdef GL_ES
precision highp float;
precision highp sampler2D;
#endif

in vec2 v_texcoord;
out vec4 shown;

#ifdef EXTERNAL
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform sampler2D tex_u;
uniform sampler2D tex_v;

// How to read brightness and colour: a factor and what to take away, for each.
uniform vec4 values;
// How much of the two colours goes into red, green, green and blue.
uniform vec4 colours;

uniform float peak;
uniform float white;
uniform float knee;

const float M1 = 0.1593017578125;
const float M2 = 78.84375;
const float C1 = 0.8359375;
const float C2 = 18.8515625;
const float C3 = 18.6875;

vec3 pq_light(vec3 value) {
    vec3 part = pow(clamp(value, 0.0, 1.0), vec3(1.0 / M2));
    return pow(max(part - C1, 0.0) / (C2 - C3 * part), vec3(1.0 / M1));
}

float pq(float light) {
    float part = pow(light, M1);
    return pow((C1 + C2 * part) / (1.0 + C3 * part), M2);
}

float most_of(vec3 of) {
    return max(max(of.r, of.g), of.b);
}

vec3 picture() {
#if PLANES == 1
    return texture(tex, v_texcoord).rgb;
#else
    float y = texture(tex, v_texcoord).r * values.x - values.y;
#if PLANES == 2
    vec2 uv = texture(tex_u, v_texcoord).rg;
#else
    vec2 uv = vec2(texture(tex_u, v_texcoord).r, texture(tex_v, v_texcoord).r);
#endif
    uv = uv * values.z - values.w;
    return vec3(y + colours.x * uv.y, y + colours.y * uv.x + colours.z * uv.y, y + colours.w * uv.x);
#endif
}

void main() {
    vec3 value = clamp(picture(), 0.0, 1.0);
#ifdef HLG
    vec3 scene = mix(
        value * value / 3.0,
        (exp((value - 0.55991073) / 0.17883277) + 0.28466892) / 12.0,
        step(0.5, value)
    );
    float bright = max(dot(scene, vec3(0.2627, 0.6780, 0.0593)), 1e-6);
    vec3 light = scene * pow(bright, 0.2) * 0.1;
    float most = max(most_of(light), 1e-7);
    float top = min(pq(most) / peak, 1.0);
#else
    vec3 light = pq_light(value);
    float most = max(most_of(light), 1e-7);
    float top = min(most_of(value) / peak, 1.0);
#endif
    if (top > knee) {
        float t = (top - knee) / (1.0 - knee);
        float t2 = t * t;
        float t3 = t2 * t;
        float bent = (2.0 * t3 - 3.0 * t2 + 1.0) * knee
            + (t3 - 2.0 * t2 + t) * (1.0 - knee)
            + (3.0 * t2 - 2.0 * t3) * white;
        light *= pq_light(vec3(bent * peak)).r / most;
    }
    light *= 10000.0 / 203.0;
    vec3 screen = vec3(
        dot(light, vec3(1.6605, -0.5876, -0.0728)),
        dot(light, vec3(-0.1246, 1.1329, -0.0083)),
        dot(light, vec3(-0.0182, -0.1006, 1.1187))
    );
    float grey = dot(screen, vec3(0.2126, 0.7152, 0.0722));
    float least = min(min(screen.r, screen.g), screen.b);
    if (least < 0.0) screen = grey + (screen - grey) * (grey / (grey - least));
    screen = pow(clamp(screen, 0.0, 1.0), vec3(1.0 / 2.2));
    // Ten bits become eight: a pattern too fine to see instead of bands.
    float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    shown = vec4(screen + (noise - 0.5) / 255.0, 1.0);
}
