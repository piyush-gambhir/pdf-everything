import cover from '@/public/cover.jpg';
import valley from '@/public/valley.jpg';

/** A made-up six-page report, typeset small enough to read as a real document. */

const INK = '#1c1c1c';
const SOFT = '#6b6b6b';
const RULE = '#dcdcdc';
const ACCENT = '#c8371f';

const Lines = ({
  x = 18,
  y,
  children,
  size = 5.1,
  fill = '#404040',
}: {
  x?: number;
  y: number;
  children: string[];
  size?: number;
  fill?: string;
}) => (
  <text x={x} y={y} fontSize={size} fill={fill}>
    {children.map((line, index) => (
      <tspan key={index} x={x} dy={index === 0 ? 0 : size * 1.55}>
        {line}
      </tspan>
    ))}
  </text>
);

const Title = ({ children }: { children: string }) => (
  <text x="18" y="36" fontSize="13" fontWeight="600" letterSpacing="-0.4" fill={INK}>
    {children}
  </text>
);

const TABLE = [
  ['Tide gauges', '412', '438'],
  ['River stations', '186', '201'],
  ['Weather masts', '94', '97'],
  ['Survey days', '1,240', '1,316'],
  ['Open datasets', '58', '73'],
  ['Partner ports', '21', '24'],
];

const BARS = [38, 46, 44, 58, 66, 81];

const pages = [
  <g key="cover">
    <image href={cover.src} width="200" height="158" preserveAspectRatio="xMidYMid slice" />
    <text x="18" y="196" fontSize="19" fontWeight="600" letterSpacing="-0.7" fill={INK}>
      <tspan x="18">Coastal survey</tspan>
      <tspan x="18" dy="21">
        Annual report
      </tspan>
    </text>
    <text x="18" y="254" fontSize="6" fill={SOFT}>
      January to December 2025
    </text>
  </g>,
  <g key="summary">
    <Title>Summary</Title>
    <Lines y={54} size={7} fill={INK}>
      {['The network grew for the sixth year in a', 'row, and every station reported on time.']}
    </Lines>
    <Lines y={84}>
      {[
        'We added 26 tide gauges along the northern coast and',
        'replaced the oldest instruments at the river mouths.',
        'Readings now arrive every five minutes, and each one',
        'is checked against its two nearest neighbours before',
        'it is published.',
      ]}
    </Lines>
    <Lines y={132}>
      {[
        'Survey crews spent 1,316 days in the field. Most of',
        'that time went to the estuaries, where the sea bed',
        'moves fastest and older charts are least reliable.',
      ]}
    </Lines>
    <Lines y={164}>
      {[
        'Fifteen new datasets are open to the public. The most',
        'requested is still the hourly tide record, followed',
        'by the storm surge archive.',
      ]}
    </Lines>
    <path d="M18 202h164" stroke={RULE} strokeWidth=".6" />
    {[
      ['438', 'tide gauges'],
      ['1,316', 'survey days'],
      ['73', 'open datasets'],
    ].map(([value, label], index) => (
      <g key={label} transform={`translate(${18 + index * 56} 222)`}>
        <text fontSize="13" fontWeight="600" letterSpacing="-0.4" fill={INK}>
          {value}
        </text>
        <text y="10" fontSize="5" fill={SOFT}>
          {label}
        </text>
      </g>
    ))}
  </g>,
  <g key="chart">
    <Title>Readings published</Title>
    <Lines y={52}>{['Millions of readings a year, all stations combined.']}</Lines>
    {[0, 1, 2, 3, 4].map((line) => (
      <g key={line}>
        <path d={`M34 ${178 - line * 25}h148`} stroke={RULE} strokeWidth=".6" />
        <text x="28" y={180 - line * 25} fontSize="5" textAnchor="end" fill={SOFT}>
          {line * 20}
        </text>
      </g>
    ))}
    {BARS.map((value, index) => (
      <g key={index}>
        <rect
          x={40 + index * 24}
          y={178 - value * 1.25}
          width="15"
          height={value * 1.25}
          fill={index === BARS.length - 1 ? ACCENT : '#c9c9c9'}
        />
        <text x={47.5 + index * 24} y="188" fontSize="5" textAnchor="middle" fill={SOFT}>
          {2020 + index}
        </text>
      </g>
    ))}
    <Lines y={210}>
      {[
        'The jump in 2025 comes from the shorter reporting',
        'interval. The number of stations rose by six percent',
        'over the same period.',
      ]}
    </Lines>
  </g>,
  <g key="table">
    <Title>The network</Title>
    <g fontSize="5" fill={SOFT}>
      <text x="18" y="58">
        Type
      </text>
      <text x="142" y="58" textAnchor="end">
        2024
      </text>
      <text x="182" y="58" textAnchor="end">
        2025
      </text>
    </g>
    <path d="M18 63h164" stroke={INK} strokeWidth=".7" />
    {TABLE.map(([name, before, after], row) => (
      <g key={name} transform={`translate(0 ${75 + row * 17})`} fontSize="6" fill={INK}>
        <text x="18">{name}</text>
        <text x="142" textAnchor="end" fill={SOFT}>
          {before}
        </text>
        <text x="182" textAnchor="end" fontWeight="600">
          {after}
        </text>
        <path d="M18 6h164" stroke={RULE} strokeWidth=".6" />
      </g>
    ))}
    <Lines y={196}>
      {[
        'Counts are taken on 31 December. Stations that were',
        'offline for more than ninety days are left out, and',
        'shared stations are counted once.',
      ]}
    </Lines>
  </g>,
  <g key="field">
    <image href={valley.src} x="18" y="22" width="164" height="98" preserveAspectRatio="xMidYMid slice" />
    <text x="18" y="129" fontSize="4.6" fill={SOFT}>
      Station 214, reached on foot in all seasons.
    </text>
    <text x="18" y="152" fontSize="13" fontWeight="600" letterSpacing="-0.4" fill={INK}>
      From the field
    </text>
    <Lines y={168}>
      {[
        'The inland stations take the longest to reach. A crew',
        'of two walks in with batteries, spare sensors and four',
        'days of food, and walks out with the old equipment.',
      ]}
    </Lines>
    <Lines y={200}>
      {[
        'This year we moved six of them to solar power. They',
        'now need one visit a year instead of three.',
      ]}
    </Lines>
  </g>,
  <g key="approval">
    <Title>Approval</Title>
    <Lines y={54}>
      {[
        'This report was reviewed by the survey board and',
        'approved for publication on 12 February 2026.',
        'Corrections are listed with the online edition.',
      ]}
    </Lines>
    {[
      ['M12 0c5-16 11-15 9-3s5 3 9-3 7-2 5 3 7 2 13-5 9 4 15 1', 'Chair of the board'],
      ['M8-2c8-14 14-10 8 0s8-14 13-9-6 12 3 8 9-9 13-5 6 4 16-2', 'Head of survey'],
    ].map(([path, role], index) => (
      <g key={role} transform={`translate(18 ${132 + index * 58})`}>
        <path d={path} fill="none" stroke="#24408f" strokeWidth="1.3" strokeLinecap="round" />
        <path d="M0 10h92" stroke={INK} strokeWidth=".6" />
        <text y="19" fontSize="5" fill={SOFT}>
          {role}
        </text>
      </g>
    ))}
  </g>,
];

export function ReportPage({ index }: { index: number }) {
  return (
    <svg viewBox="0 0 200 272" className="block size-full" textRendering="geometricPrecision" aria-hidden>
      {pages[index]}
    </svg>
  );
}
