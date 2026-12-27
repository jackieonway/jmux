import React from "react";
export default function Art() {
  return (
    <svg viewBox="0 0 415 210" className="scene" aria-hidden="true">
      <defs>
        <linearGradient id="lid" x2="1" y2="1">
          <stop stopColor="#6d8c9c" />
          <stop offset=".45" stopColor="#253d54" />
          <stop offset="1" stopColor="#15213a" />
        </linearGradient>
        <linearGradient id="case" x2=".9" y2=".4">
          <stop stopColor="#f5fdff" />
          <stop offset=".4" stopColor="#ccdee8" />
          <stop offset="1" stopColor="#adc6d5" />
        </linearGradient>
        <linearGradient id="desk" x2=".93" y2="1">
          <stop stopColor="#0d1e37" />
          <stop offset=".6" stopColor="#183a55" />
          <stop offset="1" stopColor="#087d89" />
        </linearGradient>
        <linearGradient id="beam">
          <stop stopColor="#0ec9a4" />
          <stop offset="1" stopColor="#20a6d0" />
        </linearGradient>
        <pattern id="grid" width="42" height="23" patternUnits="userSpaceOnUse">
          <path
            d="M0 0 42 23M42 0 0 23"
            stroke="#36a897"
            opacity=".19"
            strokeWidth=".65"
          />
        </pattern>
        <radialGradient id="fog">
          <stop offset=".44" stopColor="#fff" />
          <stop offset="1" stopColor="#fff" stopOpacity="0" />
        </radialGradient>
        <mask id="fade">
          <ellipse fill="url(#fog)" cx="218" cy="130" rx="253" ry="144" />
        </mask>
        <filter id="blur" x="-60%" y="-80%" width="220%" height="260%">
          <feGaussianBlur stdDeviation="6" />
        </filter>
        <clipPath id="screen">
          <rect x="5" y="5" width="140" height="89" rx="4" />
        </clipPath>
      </defs>
      <rect width="415" height="210" fill="url(#grid)" mask="url(#fade)" />
      <g fill="#52bdb0">
        <circle cx="64" cy="104" r="2" />
        <circle cx="294" cy="69" r="2" />
        <circle cx="105" cy="173" r="2.5" />
        <circle cx="357" cy="150" r="2" />
      </g>
      <g transform="translate(1 4)">
        <ellipse
          cx="202"
          cy="168"
          rx="108"
          ry="32"
          transform="rotate(6 210 149)"
          fill="#214568"
          opacity=".2"
          filter="url(#blur)"
        />
        <path
          d="M98 138 224 178 294 146 294 151Q294 154 290 156L228 197Q222 201 214 198L98 152Q94 150 96 144Z"
          fill="url(#lid)"
        />
        <g transform="matrix(.84 .33 -.72 .44 170 97)">
          <rect
            width="150"
            height="105"
            rx="7"
            fill="url(#case)"
            stroke="#edf9fc"
          />
          <rect x="11" y="15" width="128" height="54" rx="4" fill="#718ca1" />
          {Array.from({ length: 5 }, (_, i) => (
            <g key={i}>
              {Array.from({ length: 13 }, (_, j) => (
                <rect
                  key={j}
                  x={13 + j * 9.6}
                  y={17 + 10.3 * i}
                  width="8"
                  height="8.1"
                  rx="1.2"
                  fill="#20354a"
                />
              ))}
            </g>
          ))}
          <rect x="45" y="58" width="55" height="8" rx="1" fill="#2b445c" />
          <rect
            x="52"
            y="74"
            width="46"
            height="25"
            rx="3"
            stroke="#89acbc"
            fill="#bed3df"
          />
        </g>
        <g transform="matrix(.84 .33 -.11 .93 181 4)">
          <rect
            x="2.3"
            y="-2"
            width="150"
            height="100"
            rx="7"
            fill="url(#case)"
            stroke="#658599"
          />
          <rect width="150" height="100" rx="7" fill="url(#lid)" />
          <rect x="1" y="1" width="148" height="98" rx="6" fill="#0c1a2b" />
          <rect x="5" y="5" width="140" height="89" rx="4" fill="url(#desk)" />
          <g clipPath="url(#screen)">
            {Array.from({ length: 17 }, (_, i) => (
              <path
                key={i}
                fill="none"
                stroke="#61ead7"
                strokeWidth=".85"
                opacity={0.13 + i * 0.023}
                d={`M0 ${72 + i * 2} Q35 ${39 + i * 3} 80 ${71 + i} T158 ${26 + i * 3}`}
              />
            ))}
          </g>
          <g
            strokeWidth="5.5"
            strokeLinecap="round"
            strokeLinejoin="round"
            fill="none"
          >
            <path d="M57 34 69 44 57 54" stroke="white" />
            <path d="M77 31H92V50A12 12 0 0 1 74 60" stroke="#65e6cb" />
          </g>
        </g>
      </g>
      <path
        d="M94 151Q110 176 148 187L164 194Q175 199 184 194L193 189"
        stroke="#58cdb2"
        fill="none"
        strokeWidth="6"
        opacity=".15"
      />
      <path
        d="M94 151Q110 176 148 187L164 194Q175 199 184 194L193 189"
        stroke="url(#beam)"
        strokeWidth="2"
        strokeDasharray="4 5"
        strokeLinecap="round"
        fill="none"
      />
      <ellipse
        cx="100"
        cy="158"
        rx="36"
        ry="9"
        fill="#18485d"
        opacity=".22"
        filter="url(#blur)"
      />
      <g transform="matrix(.88 .36 -.08 1 80 65)">
        <rect
          x="3.5"
          y="-2"
          width="49"
          height="84"
          rx="8"
          fill="#7792a4"
          stroke="#567587"
        />
        <rect
          width="49"
          height="84"
          rx="8"
          fill="#0d1e31"
          stroke="#b2cfd8"
          strokeWidth="1.5"
        />
        <rect x="3" y="3" width="43" height="78" rx="6" fill="url(#desk)" />
        <rect x="18" y="5" width="14" height="3" rx="2" fill="#061323" />
        <circle cx="24.5" cy="41" r="14" fill="#6be8cb" opacity=".15" />
        <circle cx="24.5" cy="41" r="10" fill="#62e9c9" />
        <path
          d="m20 41 3.4 3.4 6-7"
          stroke="#073645"
          strokeWidth="2.3"
          strokeLinecap="round"
          fill="none"
        />
        <rect x="16" y="76" width="17" height="1.4" rx="1" fill="#d6e6ed" />
      </g>
    </svg>
  );
}
