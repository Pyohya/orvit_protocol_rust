// 3D 뷰 셰이더: 격자, 관절 점. 색은 index.css 토큰을 linear로 넣어서 셰이더 끝에서 sRGB로 되돌린다
// 셰이더 문자열 안 주석은 ASCII만 (WebGL)

import { Color, DoubleSide, ShaderMaterial, Vector2 } from "three";

export const TOKENS = {
  line3: "#28282b",
  fg2: "#e3e4e6",
  fg3: "#959597",
  fg4: "#565759",
  frame: "#09090a",
  // 축 색: X err, Y ok, Z blue 토큰
  axisX: "#eb5757",
  axisY: "#27a644",
  axisZ: "#4ea7fc",
};

// 격자 평면 0 = 바닥 XZ, 1 = 정면 XY, 2 = 측면 ZY. 10 cm 선은 몇 px보다 촘촘해지면 사라진다
export function gridMaterial() {
  return new ShaderMaterial({
    transparent: true,
    depthWrite: false,
    side: DoubleSide,
    uniforms: {
      uMode: { value: 0 },
      uCenter: { value: new Vector2() },
      uFade: { value: 20 },
      uMinor: { value: new Color(TOKENS.line3) },
      uMajor: { value: new Color(TOKENS.fg4) },
      uAxisX: { value: new Color(TOKENS.axisX) },
      uAxisY: { value: new Color(TOKENS.axisY) },
      uAxisZ: { value: new Color(TOKENS.axisZ) },
    },
    vertexShader: /* glsl */ `
      varying vec3 vWorld;
      void main() {
        vec4 w = modelMatrix * vec4(position, 1.0);
        vWorld = w.xyz;
        gl_Position = projectionMatrix * viewMatrix * w;
      }
    `,
    fragmentShader: /* glsl */ `
      uniform int uMode;
      uniform vec2 uCenter;
      uniform float uFade;
      uniform vec3 uMinor;
      uniform vec3 uMajor;
      uniform vec3 uAxisX;
      uniform vec3 uAxisY;
      uniform vec3 uAxisZ;
      varying vec3 vWorld;

      // Coverage of a line about 'px' pixels wide on a grid of 'cell' metres.
      float lines(vec2 p, float cell, float px) {
        vec2 c = p / cell;
        vec2 d = max(fwidth(c), vec2(1e-6));
        vec2 g = abs(fract(c - 0.5) - 0.5) / d;
        return 1.0 - clamp(min(g.x, g.y) - (px - 1.0) * 0.5, 0.0, 1.0);
      }
      // Cells per pixel; lines fade out before they turn into a grey wash.
      float density(vec2 p, float cell) {
        vec2 d = fwidth(p / cell);
        return max(d.x, d.y);
      }
      float axis(float v, float dv) {
        return 1.0 - clamp(abs(v) / max(dv, 1e-6) - 0.1, 0.0, 1.0);
      }

      void main() {
        vec2 p = uMode == 0 ? vWorld.xz : (uMode == 1 ? vWorld.xy : vWorld.zy);
        vec2 dp = fwidth(p);

        float minor = lines(p, 0.1, 1.0) * (1.0 - smoothstep(0.07, 0.17, density(p, 0.1)));
        float major = lines(p, 1.0, 1.25) * (1.0 - smoothstep(0.3, 0.6, density(p, 1.0)));
        vec3 colA = uMode == 2 ? uAxisZ : uAxisX;  // the line where p.y == 0
        vec3 colB = uMode == 0 ? uAxisZ : uAxisY;  // the line where p.x == 0
        float a = axis(p.y, dp.y);
        float b = axis(p.x, dp.x);

        vec3 col = uMinor;
        float alpha = minor * 0.6;
        col = mix(col, uMajor, major);
        alpha = max(alpha, major * 0.6);
        col = mix(col, colB, b);
        alpha = max(alpha, b * 0.6);
        col = mix(col, colA, a);
        alpha = max(alpha, a * 0.6);

        float fade = 1.0 - smoothstep(uFade * 0.35, uFade, length(p - uCenter));
        alpha *= fade;
        if (alpha < 0.004) discard;
        gl_FragColor = vec4(col, alpha);
        #include <colorspace_fragment>
      }
    `,
  });
}

// 본 위에 그리는 관절 점 (px 크기, 어두운 테두리)
export function jointMaterial(px: number) {
  return new ShaderMaterial({
    transparent: true,
    depthTest: false,
    uniforms: {
      uSize: { value: px },
      uFill: { value: new Color(TOKENS.fg2) },
      uEdge: { value: new Color(TOKENS.frame) },
    },
    vertexShader: /* glsl */ `
      uniform float uSize;
      void main() {
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
        gl_PointSize = uSize;
      }
    `,
    fragmentShader: /* glsl */ `
      uniform vec3 uFill;
      uniform vec3 uEdge;
      void main() {
        float r = length(gl_PointCoord * 2.0 - 1.0);
        float a = 1.0 - smoothstep(0.82, 1.0, r);
        if (a <= 0.0) discard;
        gl_FragColor = vec4(mix(uFill, uEdge, smoothstep(0.46, 0.6, r)), a);
        #include <colorspace_fragment>
      }
    `,
  });
}
